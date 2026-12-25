//! Bloqueio do app por senha: uma tranca de tela só, para o app inteiro (todas as contas dividem o mesmo
//! `AppLock`). Não cifra nada e não fecha a API local: o MCP do Claude Code continua lendo e enviando.
//!
//! O arquivo (`FILE`) guarda o verificador, o tempo do bloqueio automático e os erros seguidos:
//! - ausente: não há senha (é também o estado de quem nunca usou);
//! - ilegível ou estragado: o app abre BLOQUEADO e nenhuma senha serve; cada tentativa relê o arquivo (pode ter
//!   sido uma falha de leitura passageira) e "Esqueci a senha" é a saída.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use inbox_core::calls::{Call, CallPhase};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::app::{AppState, Shared, data_media_dir};
use crate::http::{ApiResult, HttpError, json as ok, json_status};
use crate::password::{self, Tries, Verifier};
use crate::routes::Ctx;

pub const FILE: &str = "app-lock.json";
const AUTO_LOCK_MINUTES: [u64; 5] = [0, 1, 5, 15, 60];
const DEFAULT_AUTO_LOCK: u64 = 15;
/// Palavra digitada no "Esqueci a senha". Conferida aqui também: um pedido solto à rota não sai de conta nenhuma.
const FORGOT_WORD: &str = "APAGAR";

/// Relógio em ms que só anda para a frente, alheio à hora do computador.
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

pub fn default_clock() -> Clock {
    let start = std::time::Instant::now();
    Arc::new(move || start.elapsed().as_millis() as u64)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    verifier: Verifier,
    auto_lock_minutes: u64,
    failures: u32,
}

enum Saved {
    None,
    Unreadable,
    Password(Stored),
}

fn load(file: &Path) -> Saved {
    match std::fs::read(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Saved::None,
        Err(_) => Saved::Unreadable,
        Ok(bytes) => match serde_json::from_slice::<Stored>(&bytes) {
            Ok(s) if s.verifier.is_valid() => Saved::Password(s),
            _ => Saved::Unreadable,
        },
    }
}

/// O que a interface sabe do bloqueio. Nunca leva senha nem verificador.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockStatus {
    pub enabled: bool,
    pub locked: bool,
    pub auto_lock_minutes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
}

#[derive(Debug)]
pub enum LockError {
    Wrong(u64),
    Wait(u64),
    Short,
    NoPassword,
    Locked,
    Unreadable,
    AccountDown,
    InCall,
    BadMinutes,
    UnknownAction,
    Other(anyhow::Error),
}

impl IntoResponse for LockError {
    fn into_response(self) -> Response {
        let (status, message, retry) = match self {
            Self::Wrong(ms) => (401, "Senha incorreta.", Some(ms)),
            Self::Wait(ms) => (429, "Muitas tentativas. Espere para tentar de novo.", Some(ms)),
            Self::Short => (400, "A senha precisa ter pelo menos 6 caracteres.", None),
            Self::NoPassword => (409, "O bloqueio do app não tem senha definida.", None),
            Self::Locked => (423, "O app está bloqueado.", None),
            Self::Unreadable => (409, "Não foi possível ler a senha salva neste computador. Feche e abra o app; se continuar, use “Esqueci a senha”.", None),
            Self::AccountDown => (409, "Uma das contas não abriu, então não dá para sair dela. Feche e abra o app e tente de novo.", None),
            Self::InCall => (409, "Encerre a chamada antes de bloquear o app.", None),
            Self::BadMinutes => (400, "Tempo inválido. Use 0, 1, 5, 15 ou 60 minutos.", None),
            Self::UnknownAction => (404, "Rota não encontrada.", None),
            Self::Other(e) => return HttpError::from(e).into_response(),
        };
        let mut body = json!({ "error": message });
        if let Some(ms) = retry {
            body["retryAfterMs"] = json!(ms);
        }
        json_status(StatusCode::from_u16(status).unwrap(), &body)
    }
}

type Res<T = ()> = Result<T, LockError>;

struct Inner {
    saved: Saved,
    locked: bool,
    last_activity: u64,
    tries: Tries,
}

impl Inner {
    /// Aplica o tempo parado. Todo acesso passa por aqui antes: atividade que chega depois do prazo (ex.: a volta
    /// da suspensão) encontra o app já bloqueado, sem depender de um timer ter rodado.
    fn settle(&mut self, now: u64) {
        match &self.saved {
            Saved::None => self.locked = false,
            Saved::Unreadable => self.locked = true,
            Saved::Password(s) => {
                let limit = s.auto_lock_minutes.saturating_mul(60_000);
                self.locked |= limit > 0 && now.saturating_sub(self.last_activity) >= limit;
            }
        }
    }
}

pub struct AppLock {
    file: PathBuf,
    clock: Clock,
    inner: Mutex<Inner>,
    /// Uma operação com senha por vez: pedidos em paralelo não furam a espera entre tentativas.
    op: Mutex<()>,
    changed: watch::Sender<()>,
    /// Contas do app pela pasta de dados; `None` = ainda não subiu ou falhou ao subir.
    accounts: Mutex<HashMap<PathBuf, Option<Weak<AppState>>>>,
    /// Pastas fora das contas com cópia de foto ou mídia: "Esqueci a senha" também as apaga.
    copies: Mutex<Vec<PathBuf>>,
}

impl std::fmt::Debug for AppLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppLock").finish_non_exhaustive()
    }
}

impl AppLock {
    /// Abre já bloqueado quando há senha.
    pub fn open(file: PathBuf, clock: Clock) -> Arc<Self> {
        let now = clock();
        let saved = load(&file);
        let failures = if let Saved::Password(s) = &saved { s.failures } else { 0 };
        let inner = Inner { locked: !matches!(saved, Saved::None), saved, last_activity: now, tries: Tries::resume(failures, now) };
        Arc::new(Self { file, clock, inner: Mutex::new(inner), op: Mutex::new(()), changed: watch::channel(()).0, accounts: Mutex::default(), copies: Mutex::default() })
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.settle(self.now());
        inner
    }

    pub fn status(&self) -> LockStatus {
        let i = self.inner();
        LockStatus {
            enabled: !matches!(i.saved, Saved::None),
            locked: i.locked,
            auto_lock_minutes: if let Saved::Password(s) = &i.saved { s.auto_lock_minutes } else { 0 },
            retry_after_ms: i.tries.wait(self.now()),
        }
    }

    pub fn locked(&self) -> bool {
        self.inner().locked
    }

    /// Alguém usou a janela: a contagem do tempo parado recomeça. Se o prazo já passou (volta da suspensão), o app
    /// está bloqueado: avisa as páginas já, sem esperar a volta do `watch`.
    pub fn touch(&self) {
        let now = self.now();
        let mut i = self.inner();
        if i.locked {
            drop(i);
            self.changed.send_replace(());
        } else {
            i.last_activity = now;
        }
    }

    /// Bloqueio pedido pela pessoa. Recusado durante uma chamada, em qualquer conta: a tela de bloqueio esconderia o
    /// botão de encerrar com o microfone aberto.
    fn lock_by_hand(&self) -> Res {
        let up: Vec<Shared> = self.accounts.lock().unwrap().values().flatten().filter_map(Weak::upgrade).collect();
        if up.iter().filter_map(|a| a.wa.current_call()).any(|c| mic_in_use(&c)) {
            return Err(LockError::InCall);
        }
        self.lock_now();
        Ok(())
    }

    fn lock_now(&self) {
        self.inner().locked = true;
        self.changed.send_replace(());
    }

    fn write(&self, stored: &Stored) -> anyhow::Result<()> {
        crate::mcp::write_private(&self.file, &serde_json::to_vec(stored)?)?;
        Ok(())
    }

    /// Confere a senha contando a tentativa. Quem chama segura `op`.
    fn check(&self, password: &str) -> Res<Stored> {
        let mut stored = {
            let mut i = self.inner();
            if matches!(i.saved, Saved::Unreadable) {
                i.saved = load(&self.file);
                // A espera guardada no arquivo volta junto com a senha.
                if let Saved::Password(s) = &i.saved {
                    i.tries = Tries::resume(s.failures, self.now());
                }
            }
            match &i.saved {
                Saved::None => return Err(LockError::NoPassword),
                Saved::Unreadable => return Err(LockError::Unreadable),
                Saved::Password(s) => match i.tries.wait(self.now()) {
                    Some(ms) => return Err(LockError::Wait(ms)),
                    None => s.clone(),
                },
            }
        };
        let right = stored.verifier.matches(password);
        let now = self.now();
        let mut i = self.inner();
        let before = stored.failures;
        if right {
            i.tries = Tries::default();
            stored.failures = 0;
        } else {
            stored.failures = i.tries.fail(now);
        }
        i.saved = Saved::Password(stored.clone());
        drop(i);
        if stored.failures != before {
            // Sem conseguir gravar, a espera ainda vale enquanto o app estiver aberto.
            if let Err(e) = self.write(&stored) {
                eprintln!("[bloqueio] não consegui gravar as tentativas: {e}");
            }
        }
        if right { Ok(stored) } else { Err(LockError::Wrong(self.inner().tries.wait(now).unwrap_or(0))) }
    }

    fn op(&self) -> MutexGuard<'_, ()> {
        self.op.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn unlock(&self, password: &str) -> Res {
        let _op = self.op();
        self.check(password)?;
        let now = self.now();
        let mut i = self.inner();
        i.locked = false;
        i.last_activity = now;
        drop(i);
        self.changed.send_replace(());
        Ok(())
    }

    /// Define a senha ou, se já há uma, troca (só com a atual certa).
    pub fn set_password(&self, current: &str, new: &str) -> Res {
        let _op = self.op();
        if !password::long_enough(new) {
            return Err(LockError::Short);
        }
        let auto_lock_minutes = match self.check(current) {
            Ok(old) => old.auto_lock_minutes,
            Err(LockError::NoPassword) => DEFAULT_AUTO_LOCK,
            Err(e) => return Err(e),
        };
        self.store(Stored { verifier: Verifier::new(new), auto_lock_minutes, failures: 0 })
    }

    fn store(&self, stored: Stored) -> Res {
        self.write(&stored).map_err(LockError::Other)?;
        let now = self.now();
        let mut i = self.inner();
        i.last_activity = now;
        i.saved = Saved::Password(stored);
        drop(i);
        self.changed.send_replace(());
        Ok(())
    }

    pub fn remove_password(&self, current: &str) -> Res {
        let _op = self.op();
        self.check(current)?;
        self.erase()
    }

    /// Apaga o arquivo antes de liberar: se o disco recusar, o app continua com senha.
    fn erase(&self) -> Res {
        gone(std::fs::remove_file(&self.file)).map_err(LockError::Other)?;
        let mut i = self.inner();
        i.saved = Saved::None;
        i.tries = Tries::default();
        i.locked = false;
        drop(i);
        self.changed.send_replace(());
        Ok(())
    }

    /// Só desbloqueado: na tela de bloqueio ninguém afrouxa o tempo.
    pub fn set_auto_lock(&self, minutes: u64) -> Res {
        if !AUTO_LOCK_MINUTES.contains(&minutes) {
            return Err(LockError::BadMinutes);
        }
        let _op = self.op();
        let stored = match &self.inner() {
            i if i.locked => return Err(LockError::Locked),
            i => match &i.saved {
                Saved::Password(s) => Stored { auto_lock_minutes: minutes, ..s.clone() },
                _ => return Err(LockError::NoPassword),
            },
        };
        self.store(stored)
    }

    /// Conta que existe no app, mesmo que o servidor dela não suba: "Esqueci a senha" não vale sem sair dela.
    pub fn expect_account(&self, data_dir: &Path) {
        self.accounts.lock().unwrap().entry(data_dir.to_path_buf()).or_default();
    }

    /// Pasta com cópia de foto ou mídia que o "Esqueci a senha" também apaga.
    pub fn erase_on_forget(&self, dir: PathBuf) {
        self.copies.lock().unwrap().push(dir);
    }

    pub(crate) fn account_up(&self, app: &Shared) {
        self.accounts.lock().unwrap().insert(app.data_dir.clone(), Some(Arc::downgrade(app)));
    }

    pub fn account_removed(&self, data_dir: &Path) {
        self.accounts.lock().unwrap().remove(data_dir);
    }

    /// "Esqueci a senha": sai de todas as contas, depois apaga os dados e só então a senha. Falhou no meio, a senha
    /// fica e dá para repetir; os dados só começam a sair quando nenhuma conta está mais conectada.
    async fn forget<F, Fut>(&self, sign_out: F) -> Res
    where
        F: Fn(Shared) -> Fut,
        Fut: Future<Output = anyhow::Result<()>>,
    {
        if !self.status().enabled {
            return Err(LockError::NoPassword);
        }
        let up: Option<Vec<Shared>> = self.accounts.lock().unwrap().values().map(|a| a.as_ref()?.upgrade()).collect();
        let up = up.ok_or(LockError::AccountDown)?;
        for app in &up {
            sign_out(app.clone()).await.map_err(LockError::Other)?;
        }
        // Ponto único do "apagar os dados": sem esta linha, "Esqueci a senha" só sai das contas.
        self.erase_local_data(up).await.map_err(LockError::Other)?;
        let _op = self.op();
        self.erase()
    }

    /// Apaga conversas, mídias, fotos, textos da IA e logs de todas as contas, e as cópias fora delas. Sem isto,
    /// "Esqueci a senha" abriria tudo o que a tranca esconde: as conversas salvas aparecem mesmo sem WhatsApp conectado.
    async fn erase_local_data(&self, apps: Vec<Shared>) -> anyhow::Result<()> {
        let copies = self.copies.lock().unwrap().clone();
        tokio::task::spawn_blocking(move || {
            for app in apps {
                app.store.clear_conversations()?;
                gone(std::fs::remove_dir_all(data_media_dir(&app.data_dir)))?;
                // As três últimas são da IA (`inbox-ai/src/service.rs`): texto de áudio, perfil do contato e tradução.
                for name in ["photos", "transcripts", "personas", "translations"] {
                    gone(std::fs::remove_dir_all(app.data_dir.join(name)))?;
                }
                for log in [&app.delivery.file, &app.conn_log] {
                    gone(std::fs::remove_file(log))?;
                    gone(std::fs::remove_file(crate::dlog::rotated(log)))?;
                }
                app.broadcast("reload", &Value::Null);
            }
            copies.into_iter().try_for_each(|dir| gone(std::fs::remove_dir_all(dir)))
        })
        .await?
    }
}

/// Chamada feita ou atendida; a que só está tocando não prende o bloqueio.
fn mic_in_use(call: &Call) -> bool {
    matches!(call.state, CallPhase::Calling | CallPhase::Connecting | CallPhase::Active)
}

async fn sign_out(app: Shared) -> anyhow::Result<()> {
    if app.wa.enabled() { app.wa.logout().await } else { Ok(()) }
}

/// Apagar o que já não existe não é erro.
fn gone(removed: std::io::Result<()>) -> anyhow::Result<()> {
    match removed {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Manda o evento `lock` às páginas desta conta a cada mudança, inclusive a do tempo parado.
pub async fn watch(app: Shared) {
    let mut changes = app.lock.changed.subscribe();
    let mut last = app.lock.status();
    loop {
        tokio::select! {
            r = changes.changed() => if r.is_err() { return },
            () = tokio::time::sleep(std::time::Duration::from_secs(5)) => {
                // Chamada em andamento conta como uso: bloquear no meio esconderia o botão de encerrar.
                if app.wa.current_call().is_some() {
                    app.lock.touch();
                }
            }
        }
        let now = LockStatus { retry_after_ms: None, ..app.lock.status() };
        if now != last {
            app.broadcast("lock", &now);
            last = now;
        }
    }
}

/// `POST /api/lock/<ação>`.
pub async fn act(ctx: &mut Ctx, action: &str) -> ApiResult {
    let body = ctx.body().await?;
    let lock = ctx.app.lock.clone();
    let action = action.to_string();
    let done = if action == "forgot" {
        if body["confirm"] != FORGOT_WORD {
            return Err(HttpError::new(400, format!("Digite {FORGOT_WORD} para confirmar.")));
        }
        lock.forget(sign_out).await
    } else {
        // Conferir senha é lento de propósito: fora das threads do tokio.
        tokio::task::spawn_blocking(move || {
            let text = |key: &str| body[key].as_str().unwrap_or_default();
            match action.as_str() {
                "lock" => lock.lock_by_hand(),
                "activity" => {
                    lock.touch();
                    Ok(())
                }
                "auto" => lock.set_auto_lock(body["minutes"].as_u64().unwrap_or(u64::MAX)),
                "password" => lock.set_password(text("current"), text("password")),
                "remove" => lock.remove_password(text("current")),
                "unlock" => lock.unlock(text("password")),
                _ => Err(LockError::UnknownAction),
            }
        })
        .await?
    };
    match done {
        Ok(()) => ok(&ctx.app.lock.status()),
        Err(e) => Ok(e.into_response()),
    }
}

#[cfg(test)]
mod tests;
