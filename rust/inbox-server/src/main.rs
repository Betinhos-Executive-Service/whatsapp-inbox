//! Binário do servidor: mesmas variáveis de sempre (PORT, DATA_DIR, INBOX_ROOT, DIST_DIR, WA_DISABLED).

use inbox_server::{Config, PortInUse};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(4).max_blocking_threads(16).enable_all().build()?;
    match rt.block_on(inbox_server::run(Config::from_env()?)) {
        Err(e) if e.downcast_ref::<PortInUse>().is_some() => {
            eprintln!("{e}");
            std::process::exit(1);
        }
        other => other,
    }
}
