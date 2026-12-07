//! Servidor do WhatsApp Inbox em Rust (substitui `server/main.ts`).
//! Mesmas variáveis: PORT, DATA_DIR, WA_DISABLED, DIST_DIR.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use anyhow::Context;
use inbox_core::Store;
use tokio::sync::broadcast;

mod app;
mod http;
mod prefs;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(4).max_blocking_threads(16).enable_all().build()?;
    rt.block_on(run())
}

async fn run() -> anyhow::Result<()> {
    let root = std::env::var("INBOX_ROOT").map(PathBuf::from).unwrap_or_else(|_| std::env::current_dir().unwrap());
    let port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(38291);
    let data_dir = root.join(std::env::var("DATA_DIR").unwrap_or_else(|_| "data".into()));
    let dist_dir = std::env::var("DIST_DIR").map(PathBuf::from).unwrap_or_else(|_| root.join("dist"));
    std::fs::create_dir_all(&data_dir)?;
    let db = data_dir.join("inbox.db");
    let store = Arc::new(Store::open(db.to_str().context("caminho do banco")?)?);
    let token: String = {
        use rand::Rng;
        let bytes: [u8; 24] = rand::rng().random();
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    };
    let (events, _) = broadcast::channel(1024);
    let state = Arc::new(app::AppState {
        store,
        port,
        token,
        dist_dir,
        data_dir,
        wa_disabled: std::env::var("WA_DISABLED").as_deref() == Ok("1"),
        connection: RwLock::new(app::ConnectionState { status: "iniciando".into(), qr: None, me: None, error: None, syncing: None }),
        events,
    });
    // Batida a cada 25 s para o navegador manter o SSE aberto.
    {
        let s = state.clone();
        tokio::spawn(async move {
            let mut t = tokio::time::interval(std::time::Duration::from_secs(25));
            t.tick().await;
            loop {
                t.tick().await;
                s.broadcast("ping", &inbox_core::js::now_ms());
            }
        });
    }
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            eprintln!("A porta {port} já está em uso. O app já está aberto? Acesse http://127.0.0.1:{port}");
            std::process::exit(1);
        }
        Err(e) => return Err(e.into()),
    };
    println!("WhatsApp Inbox em http://127.0.0.1:{port}");
    axum::serve(listener, http::router(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
