//! Conversas trancadas com código. A tabela `locked_chats` diz quais são, pelo JID, e o `Store` as deixa fora de toda consulta
//! geral; aqui ficam o código (um só para todas as contas) e a pasta "Trancadas", aberta ou fechada por conta.
//!
//! É tranca de tela: o banco não é cifrado. O MCP nunca vê trancada, nem com a pasta aberta.
//!
//! O arquivo (`FILE`) guarda só o verificador e os erros seguidos. Não há recuperação: sem o arquivo, o próximo
//! acesso à pasta define um código novo e as conversas continuam trancadas.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use inbox_core::calls::{Call, CallPhase};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::actions::R;
use crate::app::AppState;
use crate::http::{ApiResult, HttpError, json as ok, json_status};
use crate::lock::Clock;
use crate::password::{self, Tries, Verifier};
use crate::routes::Ctx;

pub const FILE: &str = "chat-lock.json";

#[derive(Serialize, Deserialize)]
struct Stored {
    verifier: Verifier,
    failures: u32,
}

#[derive(Debug)]
pub enum CodeError {
    Wrong(u64),
    Wait(u64),
    Short,
    Undefined,
    Defined,
    Unreadable,
    AppLocked,
    Other(anyhow::Error),
}

impl IntoResponse for CodeError {
    fn into_response(self) -> Response {
        let (status, message, retry) = match self {
            Self::Wrong(ms) => (401, "Código incorreto.", Some(ms)),
            Self::Wait(ms) => (429, "Muitas tentativas. Espere para tentar de novo.", Some(ms)),
            Self::Short => (400, "O código precisa ter pelo menos 6 caracteres.", None),
            Self::Undefined => (409, "Defina o código das conversas trancadas primeiro.", None),
            Self::Defined => (409, "O código das conversas trancadas já foi definido.", None),
            Self::Unreadable => (409, "Não foi possível ler o código salvo neste computador. Se continuar, feche o app e apague o arquivo chat-lock.json da pasta do app: as conversas continuam trancadas e você define um código novo.", None),
            Self::AppLocked => (423, "O app está bloqueado.", None),
            Self::Other(e) => return HttpError::from(e).into_response(),
        };
        let mut body = json!({ "error": message });
        if let Some(ms) = retry {
            body["retryAfterMs"] = json!(ms);
        }
        json_status(StatusCode::from_u16(status).unwrap(), &body)
    }
}

type Res<T = ()> = Result<T, CodeError>;

pub struct ChatLock {
    file: PathBuf,
    clock: Clock,
    /// Fica preso durante a conferência: pedidos em paralelo não furam a espera entre tentativas.
    tries: Mutex<Tries>,
}

impl std::fmt::Debug for ChatLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatLock").finish_non_exhaustive()
    }
}

impl ChatLock {
    pub fn open(file: PathBuf, clock: Clock) -> Arc<Self> {
        let lock = Self { tries: Mutex::default(), file, clock };
        let failures = lock.load().ok().flatten().map_or(0, |s| s.failures);
        *lock.tries.lock().unwrap() = Tries::resume(failures, lock.now());
        Arc::new(lock)
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }

    /// `None` = nenhum código definido.
    fn load(&self) -> Res<Option<Stored>> {
        match std::fs::read(&self.file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(CodeError::Unreadable),
            Ok(bytes) => serde_json::from_slice::<Stored>(&bytes).ok().filter(|s| s.verifier.is_valid()).map(Some).ok_or(CodeError::Unreadable),
        }
    }

    fn save(&self, stored: &Stored) -> anyhow::Result<()> {
        Ok(crate::mcp::write_private(&self.file, &serde_json::to_vec(stored)?)?)
    }

    pub fn defined(&self) -> bool {
        !matches!(self.load(), Ok(None))
    }

    fn wait(&self) -> Option<u64> {
        self.tries.lock().unwrap_or_else(|e| e.into_inner()).wait(self.now())
    }

    /// Só quando ainda não há código: trocar sem saber o atual abriria a pasta.
    pub fn define(&self, code: &str) -> Res {
        let mut tries = self.tries.lock().unwrap_or_else(|e| e.into_inner());
        if self.load()?.is_some() {
            return Err(CodeError::Defined);
        }
        if !password::long_enough(code) {
            return Err(CodeError::Short);
        }
        self.save(&Stored { verifier: Verifier::new(code), failures: 0 }).map_err(CodeError::Other)?;
        *tries = Tries::default();
        Ok(())
    }

    pub fn check(&self, code: &str) -> Res {
        let mut tries = self.tries.lock().unwrap_or_else(|e| e.into_inner());
        let mut stored = self.load()?.ok_or(CodeError::Undefined)?;
        if let Some(ms) = tries.wait(self.now()) {
            return Err(CodeError::Wait(ms));
        }
        let right = stored.verifier.matches(code);
        let now = self.now();
        let before = stored.failures;
        if right {
            *tries = Tries::default();
            stored.failures = 0;
        } else {
            stored.failures = tries.fail(now);
        }
        if stored.failures != before {
            // Sem conseguir gravar, a espera ainda vale enquanto o app estiver aberto.
            if let Err(e) = self.save(&stored) {
                eprintln!("[trancadas] não consegui gravar as tentativas: {e}");
            }
        }
        if right { Ok(()) } else { Err(CodeError::Wrong(tries.wait(now).unwrap_or(0))) }
    }
}

/// Conversa de que trata um evento da tela, em qualquer dos formatos que eles usam.
fn chat_of(event: &Value) -> Option<&str> {
    [&event["jid"], &event["chatJid"], &event["chat"]["jid"], &event["message"]["chatJid"]].into_iter().find_map(Value::as_str)
}

impl AppState {
    /// A pasta vale só para o período desbloqueado em que foi aberta: bloquear o app a fecha.
    pub fn folder_open(&self) -> bool {
        let opened = *self.folder.lock().unwrap();
        opened.is_some() && opened == self.lock.unlocked_period()
    }

    fn set_folder(&self, period: Option<u64>) {
        *self.folder.lock().unwrap() = period;
        self.broadcast("locked-folder", &json!({ "open": self.folder_open() }));
    }

    /// O app desktop chama ao esconder a janela: quem a reabre da bandeja encontra a pasta fechada.
    pub fn close_folder(&self) {
        if self.folder_open() {
            self.set_folder(None);
        }
    }

    /// O evento é de conversa trancada? Na dúvida (banco falhou), sim.
    pub(crate) fn about_locked(&self, event: &Value) -> bool {
        chat_of(event).is_some_and(|jid| self.store.is_locked(jid).unwrap_or(true))
    }

    /// Chamada como a tela pode ver. De conversa trancada com `hidden`: a que está tocando não aparece; a que já
    /// está em curso segue sem nome, número nem vídeo, para poder ser encerrada. A própria câmera
    /// continua dita: quem está com ela ligada precisa saber e poder desligar.
    pub fn call_view(&self, call: &Call, hidden: bool) -> Option<Value> {
        let mut view = json!(call);
        if hidden && self.about_locked(&view) {
            if call.state == CallPhase::Ringing {
                return None;
            }
            view["name"] = Value::Null;
            view["peer"] = json!("");
            view["chatJid"] = json!("");
            if let Some(fields) = view.as_object_mut() {
                fields.remove("video");
                fields.remove("peerCameraOff");
                fields.remove("videoRequest");
            }
        }
        Some(view)
    }

    /// A imagem da chamada em curso mostra quem é: de conversa trancada, só sai com a pasta aberta.
    pub fn call_video_hidden(&self) -> bool {
        !self.folder_open() && self.wa.current_call().is_some_and(|call| self.about_locked(&json!(call)))
    }
}

/// Quem pede uma ação. O MCP nunca vê conversa trancada; a tela (a página ou a janela nativa), só com a pasta aberta.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Quem {
    Tela,
    Mcp,
}

impl AppState {
    /// Quem pede não vê conversa trancada: é o MCP ou a pasta está fechada.
    pub fn locked_hidden(&self, quem: Quem) -> bool {
        quem == Quem::Mcp || !self.folder_open()
    }

    /// Esta conversa não existe para quem pede?
    pub fn hides(&self, quem: Quem, jid: &str) -> R<bool> {
        Ok(self.locked_hidden(quem) && self.store.is_locked(jid)?)
    }

    /// Como `hides`, e para o MCP também a conversa que não existe: recusadas no mesmo ponto, as duas respondem igual.
    pub fn missing(&self, quem: Quem, jid: &str) -> R<bool> {
        Ok(self.hides(quem, jid)? || (quem == Quem::Mcp && !self.store.has_chat(jid)?))
    }
}

impl Ctx {
    /// O MCP é o único que manda o token (`http.rs::guard` recusa token errado); a interface nunca manda.
    pub fn from_mcp(&self) -> bool {
        self.headers.contains_key("x-inbox-token")
    }

    pub fn quem(&self) -> Quem {
        if self.from_mcp() { Quem::Mcp } else { Quem::Tela }
    }

    pub fn locked_hidden(&self) -> bool {
        self.app.locked_hidden(self.quem())
    }

    pub fn hides(&self, jid: &str) -> R<bool> {
        self.app.hides(self.quem(), jid)
    }

    pub fn missing(&self, jid: &str) -> R<bool> {
        self.app.missing(self.quem(), jid)
    }
}

fn no_route() -> HttpError {
    HttpError::new(404, "Rota não encontrada.")
}

async fn status(ctx: &Ctx) -> ApiResult {
    let app = ctx.app.clone();
    let body = tokio::task::spawn_blocking(move || -> anyhow::Result<Value> {
        let defined = app.chat_lock.defined();
        // Sem o arquivo do código, a entrada da pasta só aparece se há o que recuperar.
        let in_use = defined || app.store.any_locked()?;
        Ok(json!({ "defined": defined, "inUse": in_use, "open": app.folder_open(), "retryAfterMs": app.chat_lock.wait() }))
    })
    .await??;
    ok(&body)
}

/// `/api/locked[/ação]`: só para a interface.
pub async fn handle(ctx: &mut Ctx, action: &str) -> ApiResult {
    if ctx.from_mcp() {
        return Err(no_route());
    }
    let app = ctx.app.clone();
    match (ctx.method.as_str(), action) {
        ("GET", "") => status(ctx).await,
        ("GET", "chats") => {
            if !app.folder_open() {
                return Err(HttpError::new(423, "A pasta Trancadas está fechada."));
            }
            ok(&app.store.list_locked_chats()?)
        }
        ("POST", "close") => {
            ctx.body().await?;
            app.set_folder(None);
            status(ctx).await
        }
        ("POST", "code" | "open") => {
            let body = ctx.body().await?;
            let define = action == "code";
            // Conferir o código é lento de propósito: fora das threads do tokio.
            let done = tokio::task::spawn_blocking(move || -> Res {
                let code = body["code"].as_str().unwrap_or_default();
                // Lido antes da conferência: bloqueio que caia no meio dela deixa a pasta fechada.
                let period = app.lock.unlocked_period().ok_or(CodeError::AppLocked)?;
                if define {
                    app.chat_lock.define(code)?;
                    // O código vale para todas as contas: as telas das outras releem o estado.
                    for account in app.lock.accounts_up() {
                        account.broadcast("reload", &Value::Null);
                    }
                    return Ok(());
                }
                app.chat_lock.check(code)?;
                app.set_folder(Some(period));
                Ok(())
            })
            .await?;
            match done {
                Ok(()) => status(ctx).await,
                Err(e) => Ok(e.into_response()),
            }
        }
        _ => Err(no_route()),
    }
}

/// `POST /api/chats/:jid/lock`. Trancada só chega aqui com a pasta aberta (`routes.rs` responde 404 antes).
pub async fn set(ctx: &mut Ctx, jid: &str) -> ApiResult {
    if ctx.from_mcp() {
        return Err(no_route());
    }
    let body = ctx.body().await?;
    let Some(locked) = body["locked"].as_bool() else { return Err(HttpError::new(400, "Informe se a conversa fica trancada.")) };
    let app = &ctx.app;
    if locked {
        if !app.chat_lock.defined() {
            return Ok(CodeError::Undefined.into_response());
        }
    }
    app.store.set_locked(jid, locked)?;
    if locked {
        // Documentos dela que o MCP salvou para o Claude ler.
        let _ = std::fs::remove_dir_all(crate::mcp_server::media_dir());
        // As páginas a tiram da tela; o desktop recolhe os avisos e apaga as cópias dele.
        app.broadcast("chat-hidden", &json!({ "jid": jid }));
    }
    app.broadcast("reload", &Value::Null);
    let mut res = ok(&json!({ "locked": locked }))?;
    if locked {
        // Foto e mídia abertas antes de trancar estão no cache do navegador por até um ano.
        res.headers_mut().insert("clear-site-data", HeaderValue::from_static("\"cache\""));
    }
    Ok(res)
}

#[cfg(test)]
mod tests;
