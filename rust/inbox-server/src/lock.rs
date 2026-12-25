//! Bloqueio do app por senha: uma tranca de tela só, para o app inteiro (todas as contas dividem o mesmo
//! `AppLock`). Não cifra nada e não fecha a API local: o MCP do Claude Code continua lendo e enviando.
//!
//! O arquivo (`FILE`) guarda o verificador, o tempo do bloqueio automático e os erros seguidos:
//! - ausente: não há senha (é também o estado de quem nunca usou);
//! - ilegível ou estragado: o app abre BLOQUEADO e nenhuma senha serve; cada tentativa relê o arquivo (pode ter
//!   sido uma falha de leitura passageira).
//!
//! Não há recuperação de senha: a saída é fechar o app e remover o arquivo.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use inbox_core::calls::{Call, CallPhase};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::watch;

use crate::app::{AppState, Shared};
use crate::http::{ApiResult, HttpError, json as ok, json_status};
use crate::password::{self, Tries, Verifier};
use crate::routes::Ctx;

pub const FILE: &str = "app-lock.json";
const AUTO_LOCK_MINUTES: [u64; 5] = [0, 1, 5, 15, 60];
const DEFAULT_AUTO_LOCK: u64 = 15;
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
            Self::Unreadable => (409, "Não foi possível ler a senha salva neste computador. Feche e abra o app; se continuar, feche-o de novo e apague o arquivo app-lock.json da pasta do app.", None),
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
    /// Quantas vezes já bloqueou: ver `unlocked_period`.
    times: u64,
    last_activity: u64,
    tries: Tries,
}

impl Inner {
    /// Aplica o tempo parado. Todo acesso passa por aqui antes: atividade que chega depois do prazo (ex.: a volta
    /// da suspensão) encontra o app já bloqueado, sem depender de um timer ter rodado.
    fn settle(&mut self, now: u64) {
        match &self.saved {
            Saved::None => self.locked = false,
            Saved::Unreadable => self.lock(),
            Saved::Password(s) => {
                let limit = s.auto_lock_minutes.saturating_mul(60_000);
                if limit > 0 && now.saturating_sub(self.last_activity) >= limit {
                    self.lock();
                }
            }
        }
    }

    fn lock(&mut self) {
        if !self.locked {
            self.locked = true;
            self.times += 1;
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
    /// Contas no ar, para recusar o bloqueio durante uma chamada.
    accounts: Mutex<Vec<Weak<AppState>>>,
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
        let inner = Inner { locked: !matches!(saved, Saved::None), saved, times: 0, last_activity: now, tries: Tries::resume(failures, now) };
        Arc::new(Self { file, clock, inner: Mutex::new(inner), op: Mutex::new(()), changed: watch::channel(()).0, accounts: Mutex::default() })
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

    /// Avisa a cada mudança do bloqueio; o estado vem de `locked`.
    pub(crate) fn changes(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    /// Número do período desbloqueado atual; `None` bloqueado. Quem guarda o número sabe depois se o app bloqueou
    /// nesse meio-tempo, mesmo já desbloqueado de novo.
    pub fn unlocked_period(&self) -> Option<u64> {
        let i = self.inner();
        (!i.locked).then_some(i.times)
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
        if self.accounts_up().iter().filter_map(|a| a.wa.current_call()).any(|c| mic_in_use(&c)) {
            return Err(LockError::InCall);
        }
        self.lock_now();
        Ok(())
    }

    fn lock_now(&self) {
        self.inner().lock();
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
        // Apaga o arquivo antes de liberar: se o disco recusar, o app continua com senha.
        match std::fs::remove_file(&self.file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(LockError::Other(e.into())),
            _ => {}
        }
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

    pub(crate) fn accounts_up(&self) -> Vec<Shared> {
        self.accounts.lock().unwrap().iter().filter_map(Weak::upgrade).collect()
    }

    pub(crate) fn account_up(&self, app: &Shared) {
        let mut accounts = self.accounts.lock().unwrap();
        accounts.retain(|a| a.strong_count() > 0);
        accounts.push(Arc::downgrade(app));
    }
}

/// Chamada feita ou atendida; a que só está tocando não prende o bloqueio.
fn mic_in_use(call: &Call) -> bool {
    matches!(call.state, CallPhase::Calling | CallPhase::Connecting | CallPhase::Active)
}

/// Manda o evento `lock` às páginas desta conta a cada mudança, inclusive a do tempo parado, e desliga a câmera da
/// chamada enquanto o app está bloqueado. Desbloquear não a religa.
pub async fn watch(app: Shared) {
    let mut changes = app.lock.changes();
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
        // A cada volta, e não só na mudança: uma câmera pedida no instante do bloqueio também desliga.
        if app.lock.locked() {
            app.wa.release_camera();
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
    // Conferir senha é lento de propósito: fora das threads do tokio.
    let done = tokio::task::spawn_blocking(move || {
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
    .await?;
    match done {
        Ok(()) => ok(&ctx.app.lock.status()),
        Err(e) => Ok(e.into_response()),
    }
}

#[cfg(test)]
mod tests;
