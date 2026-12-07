//! Servidor do WhatsApp Inbox em Rust (substitui `server/main.ts`), usável como biblioteca:
//! o app desktop sobe o servidor no mesmo processo, sem Node filho. O binário `inbox-server`
//! continua igual, lendo as mesmas variáveis de ambiente.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use anyhow::Context;
use inbox_core::Store;
use tokio::sync::{broadcast, oneshot};

pub mod app;
pub mod http;
pub mod prefs;

/// Onde o servidor guarda os dados, de onde serve a interface e em qual porta escuta.
#[derive(Clone, Debug)]
pub struct Config {
    /// Porta em 127.0.0.1; 0 escolhe uma livre (um servidor por conta no desktop).
    pub port: u16,
    /// Pasta de dados (banco `inbox.db`), já resolvida.
    pub data_dir: PathBuf,
    /// Pasta da interface compilada (`dist/`).
    pub dist_dir: PathBuf,
    pub wa_disabled: bool,
}

impl Config {
    /// Mesmas variáveis do servidor Node: INBOX_ROOT, PORT, DATA_DIR, DIST_DIR e WA_DISABLED.
    pub fn from_env() -> anyhow::Result<Self> {
        let root = std::env::var("INBOX_ROOT").map(PathBuf::from).or_else(|_| std::env::current_dir())?;
        Ok(Self {
            port: std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(38291),
            data_dir: root.join(std::env::var("DATA_DIR").unwrap_or_else(|_| "data".into())),
            dist_dir: std::env::var("DIST_DIR").map(PathBuf::from).unwrap_or_else(|_| root.join("dist")),
            wa_disabled: std::env::var("WA_DISABLED").as_deref() == Ok("1"),
        })
    }
}

/// Porta já ocupada: o chamador decide se avisa e sai (binário) ou mostra erro (desktop).
#[derive(Debug)]
pub struct PortInUse(pub u16);

impl std::fmt::Display for PortInUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "A porta {} já está em uso. O app já está aberto? Acesse http://127.0.0.1:{}", self.0, self.0)
    }
}
impl std::error::Error for PortInUse {}

/// Servidor em execução: porta real, token da execução, estado e parada limpa.
pub struct Running {
    pub port: u16,
    pub token: String,
    pub state: app::Shared,
    stop: Option<oneshot::Sender<()>>,
    done: tokio::task::JoinHandle<()>,
}

impl Running {
    /// Eventos ao vivo já no formato SSE (`event: x\ndata: {...}\n\n`), os mesmos de `/api/events`.
    pub fn events(&self) -> broadcast::Receiver<Arc<str>> {
        self.state.events.subscribe()
    }

    /// Para de aceitar conexões e espera o servidor terminar.
    pub async fn shutdown(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let _ = self.done.await;
    }
}

fn random_token() -> String {
    use rand::Rng;
    let bytes: [u8; 32] = rand::rng().random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Abre o banco, escuta em 127.0.0.1 e devolve o servidor rodando em segundo plano (tarefas tokio).
pub async fn start(config: Config) -> anyhow::Result<Running> {
    std::fs::create_dir_all(&config.data_dir)?;
    let db = config.data_dir.join("inbox.db");
    let store = Arc::new(Store::open(db.to_str().context("caminho do banco")?)?);
    // A porta real só existe depois do bind (porta 0): o guard de Host usa a efetiva.
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", config.port)).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => return Err(PortInUse(config.port).into()),
        Err(e) => return Err(e.into()),
    };
    let port = listener.local_addr()?.port();
    let token = random_token();
    let (events, _) = broadcast::channel(1024);
    let state = Arc::new(app::AppState {
        store,
        port,
        token: token.clone(),
        dist_dir: config.dist_dir,
        data_dir: config.data_dir,
        wa_disabled: config.wa_disabled,
        connection: RwLock::new(app::ConnectionState { status: "iniciando".into(), qr: None, me: None, error: None, syncing: None }),
        events,
    });
    // Batida a cada 25 s para o navegador manter o SSE aberto.
    let beat = {
        let s = state.clone();
        tokio::spawn(async move {
            let mut t = tokio::time::interval(std::time::Duration::from_secs(25));
            t.tick().await;
            loop {
                t.tick().await;
                s.broadcast("ping", &inbox_core::js::now_ms());
            }
        })
    };
    let (stop, stopped) = oneshot::channel::<()>();
    let router = http::router(state.clone());
    let done = tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await;
        beat.abort();
    });
    Ok(Running { port, token, state, stop: Some(stop), done })
}

/// Roda até Ctrl+C (uso do binário `inbox-server`).
pub async fn run(config: Config) -> anyhow::Result<()> {
    let running = start(config).await?;
    println!("WhatsApp Inbox em http://127.0.0.1:{}", running.port);
    let _ = tokio::signal::ctrl_c().await;
    running.shutdown().await;
    Ok(())
}
