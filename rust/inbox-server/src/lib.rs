//! Servidor do WhatsApp Inbox em Rust (substitui `server/main.ts`), usável como biblioteca:
//! o app desktop sobe o servidor no mesmo processo, sem Node filho. O binário `inbox-server`
//! continua igual, lendo as mesmas variáveis de ambiente.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use inbox_core::Store;
use tokio::sync::{broadcast, oneshot};

pub mod actions;
pub mod ai;
pub mod app;
mod calls;
pub mod camera;
pub mod chat_lock;
mod dlog;
pub mod evento;
mod events;
mod export;
pub mod http;
mod link_preview;
pub mod lock;
pub mod mcp;
pub mod mcp_server;
mod media;
pub use media::KNOWN_EXT;
mod pair;
mod password;
mod photos;
pub mod prefs;
pub mod routes;
mod schemas;
mod valid;
mod video;
mod voucher;
mod zip;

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
    /// Como o Claude Code abre o servidor MCP (o próprio executável com `mcp`); `None` desliga o registro.
    pub mcp_entry: Option<mcp::McpEntry>,
    /// Arquivo de descoberta (`mcp.json`) que o processo MCP lê; só o status e o comando de registro o mostram aqui.
    pub mcp_file: PathBuf,
    /// Áudio do aparelho para as chamadas de voz; `None` desliga as chamadas (`supported: false`).
    pub audio: Option<Arc<dyn inbox_core::call_audio::CallAudio>>,
    /// Câmera do aparelho para a prévia, uma só para todas as contas do desktop; `None` = sem o recurso.
    pub camera: Option<Arc<camera::Preview>>,
    /// Bloqueio por senha, um só para todas as contas do desktop; `None` cria um na pasta de dados.
    pub lock: Option<Arc<lock::AppLock>>,
    /// Código das conversas trancadas, como o `lock`.
    pub chat_lock: Option<Arc<chat_lock::ChatLock>>,
}

impl Config {
    /// Mesmas variáveis do servidor Node: INBOX_ROOT, PORT, DATA_DIR, DIST_DIR e WA_DISABLED.
    pub fn from_env() -> anyhow::Result<Self> {
        let root = std::env::var("INBOX_ROOT").map(PathBuf::from).or_else(|_| std::env::current_dir())?;
        let data_dir = root.join(std::env::var("DATA_DIR").unwrap_or_else(|_| "data".into()));
        let mcp_file = data_dir.join("mcp.json");
        Ok(Self {
            port: std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(38291),
            mcp_entry: mcp::McpEntry::for_current_exe(&mcp_file),
            mcp_file,
            data_dir,
            dist_dir: std::env::var("DIST_DIR").map(PathBuf::from).unwrap_or_else(|_| root.join("dist")),
            wa_disabled: std::env::var("WA_DISABLED").as_deref() == Ok("1"),
            audio: None,
            camera: None,
            lock: None,
            chat_lock: None,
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
    /// Eventos ao vivo, tipados, os mesmos de `/api/events` (`Emitido::sse` é o texto que sai lá).
    pub fn events(&self) -> broadcast::Receiver<Arc<evento::Emitido>> {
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

/// Folga entre o app abrir e a conferência do índice de busca.
const SEARCH_CHECK_DELAY: Duration = Duration::from_secs(30);

/// Abre o banco, escuta em 127.0.0.1 e devolve o servidor rodando em segundo plano (tarefas tokio).
pub async fn start(config: Config) -> anyhow::Result<Running> {
    start_with(config, None).await
}

/// `wa` troca o cliente do WhatsApp por um falso nos testes das rotas.
async fn start_with(config: Config, wa: Option<Arc<dyn inbox_core::wa::WaClient>>) -> anyhow::Result<Running> {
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
    let wa = wa.unwrap_or_else(|| app::make_wa(config.wa_disabled, &store, &config.data_dir, config.audio.clone(), config.camera.as_ref().map(|c| c.shared())));
    let mcp = Arc::new(ai::McpSetup { entry: config.mcp_entry.clone(), file: config.mcp_file.clone() });
    let lock = config.lock.clone().unwrap_or_else(|| lock::AppLock::open(config.data_dir.join(lock::FILE), lock::default_clock()));
    let chat_lock = config.chat_lock.clone().unwrap_or_else(|| chat_lock::ChatLock::open(config.data_dir.join(chat_lock::FILE), lock::default_clock()));
    let (ai, host) = ai::create(&store, &config.data_dir, &wa, config.wa_disabled);
    let state = Arc::new(app::AppState {
        store: store.clone(),
        port,
        token: token.clone(),
        dist_dir: config.dist_dir,
        wa_disabled: config.wa_disabled,
        ai,
        mcp,
        delivery: dlog::DeliveryLog::new(config.data_dir.join("envios.log")),
        conn_log: config.data_dir.join("conexao.log"),
        media: media::MediaStore::default(),
        photos: Arc::new(photos::Photos::new(config.data_dir.join("photos"), store, wa.clone())),
        wa,
        data_dir: config.data_dir,
        events,
        lock,
        camera: config.camera,
        chat_lock,
        folder: Default::default(),
    });
    state.lock.account_up(&state);
    host.bind(&state);
    // Eventos do WhatsApp, lembretes (a cada 30 s e já ao abrir) e a batida de 25 s do SSE.
    let mut tasks = events::start(&state);
    // Conferência completa do índice de busca: lê o banco inteiro, então espera a tela abrir.
    tasks.push(tokio::spawn({
        let store = state.store.clone();
        async move {
            tokio::time::sleep(SEARCH_CHECK_DELAY).await;
            match tokio::task::spawn_blocking(move || store.check_search()).await {
                Ok(Ok(true)) => eprintln!("[busca] índice refeito: não batia com as mensagens"),
                Ok(Err(e)) => eprintln!("[busca] não consegui conferir o índice: {e}"),
                _ => {}
            }
        }
    }));
    {
        let s = state.clone();
        tokio::spawn(async move { events::fire_reminders(&s).await });
    }
    if !config.wa_disabled && state.wa.enabled() {
        let wa = state.wa.clone();
        tokio::spawn(async move {
            if let Err(e) = wa.start().await {
                eprintln!("[whatsapp] {e}");
            }
        });
    }
    let (stop, stopped) = oneshot::channel::<()>();
    let (wa, ai) = (state.wa.clone(), state.ai.clone());
    let router = http::router(state.clone());
    let done = tokio::spawn(async move {
        // O SSE (/api/events) nunca termina sozinho: sem prazo, o desligamento gracioso esperaria a
        // página fechar a conexão para sempre e o "Sair" travaria. Depois do aviso, 3 s e corta.
        let (asked, deadline) = oneshot::channel::<()>();
        let serve = axum::serve(listener, router).with_graceful_shutdown(async move {
            let _ = stopped.await;
            let _ = asked.send(());
        });
        // O prazo precisa correr dentro do select: o handler de um braço só roda depois de os outros
        // futuros (o `serve`) serem descartados, então um sleep ali viraria só espera extra.
        let prazo = async move {
            if deadline.await.is_ok() {
                tokio::time::sleep(Duration::from_secs(3)).await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            _ = std::future::IntoFuture::into_future(serve) => {}
            _ = prazo => {}
        }
        for t in &tasks {
            t.abort();
        }
        ai.shutdown().await;
        let _ = wa.stop().await;
    });
    Ok(Running { port, token, state, stop: Some(stop), done })
}

/// Roda até Ctrl+C (uso do binário `inbox-server`).
pub async fn run(config: Config) -> anyhow::Result<()> {
    let mcp_file = config.mcp_file.clone();
    let running = start(config).await?;
    println!("WhatsApp Inbox em http://127.0.0.1:{}", running.port);
    // Deixa o servidor MCP achar esta execução (porta e token); o arquivo some ao fechar.
    let file = mcp_file;
    let info = mcp::McpInfo { port: running.port, token: running.token.clone(), account: "dev".into(), pid: std::process::id(), accounts: Vec::new() };
    if let Err(e) = mcp::write_file(&file, &info) {
        eprintln!("[mcp] não consegui gravar {}: {e}", file.display());
    }
    let _ = tokio::signal::ctrl_c().await;
    mcp::remove_file(&file);
    running.shutdown().await;
    Ok(())
}

#[cfg(test)]
mod group_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// "Sair" do desktop: com a página ligada ao SSE, a parada termina em poucos segundos.
    #[tokio::test]
    async fn shutdown_with_open_sse() {
        let dir = std::env::temp_dir().join(format!("inbox-shutdown-{}", std::process::id()));
        let cfg = Config { port: 0, data_dir: dir.clone(), dist_dir: dir.join("dist"), wa_disabled: true, mcp_entry: None, mcp_file: dir.join("mcp.json"), audio: None, camera: None, lock: None, chat_lock: None };
        let running = start(cfg).await.unwrap();
        let mut sse = tokio::net::TcpStream::connect(("127.0.0.1", running.port)).await.unwrap();
        sse.write_all(format!("GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n", running.port).as_bytes()).await.unwrap();
        let mut head = [0u8; 64];
        let n = sse.read(&mut head).await.unwrap();
        assert!(String::from_utf8_lossy(&head[..n]).starts_with("HTTP/1.1 200"));
        let stopped = tokio::time::timeout(Duration::from_secs(8), running.shutdown()).await;
        let _ = std::fs::remove_dir_all(&dir);
        assert!(stopped.is_ok(), "a parada ficou presa no SSE aberto");
    }

    /// Anexo que o navegador abriria como página roda script com acesso à API local: HTML, SVG e XML só saem como
    /// download, na mensagem e no rascunho pendente. Mídia, PDF e texto continuam abrindo no visualizador.
    #[tokio::test]
    async fn anexo_que_roda_script_so_baixa() {
        use inbox_core::inputs::{IncomingMessage, PendingDraftIn, PendingDraftMedia};
        let dir = std::env::temp_dir().join(format!("inbox-anexo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = Config { port: 0, data_dir: dir.clone(), dist_dir: dir.join("dist"), wa_disabled: true, mcp_entry: None, mcp_file: dir.join("mcp.json"), audio: None, camera: None, lock: None, chat_lock: None };
        let running = start(cfg).await.unwrap();
        let (jid, url_jid) = ("5511900000000@s.whatsapp.net", "5511900000000%40s.whatsapp.net");
        let cache = app::data_media_dir(&dir);
        std::fs::create_dir_all(&cache).unwrap();
        // id, tipo declarado por quem enviou, tipo devolvido, abre no navegador
        let cases = [
            ("h", "text/html", "text/html", false),
            ("H", " Text/HTML ; charset=utf-8", "text/html", false),
            ("s", "image/svg+xml", "image/svg+xml", false),
            ("q", "image/x+xml", "image/x+xml", false),
            ("x", "application/xhtml+xml", "application/xhtml+xml", false),
            ("m", "text/xml", "text/xml", false),
            ("d", "application/msword", "application/msword", false),
            // O Chromium lê a lista separada por vírgula e fica com o último tipo; com espaço, lê só o começo.
            ("c", "image/png, text/html", "application/octet-stream", false),
            ("e", "image/svg+xml x", "application/octet-stream", false),
            ("u", "image/é", "application/octet-stream", false),
            ("k", "image/png;,text/html", "image/png", true),
            ("j", "application/pdf;,text/html", "application/pdf", true),
            ("p", "application/pdf", "application/pdf", true),
            ("i", "image/png", "image/png", true),
            ("v", "video/mp4", "video/mp4", true),
            ("a", "audio/ogg; codecs=opus", "audio/ogg", true),
            ("t", "text/plain", "text/plain", true),
        ];
        for (id, mimetype, served, inline) in cases {
            let media = serde_json::json!({ "type": "document", "mediaKey": "k", "mimetype": mimetype, "fileName": "anexo" });
            let message = IncomingMessage { chat_jid: jid.into(), id: id.into(), at: 1, kind: "document".into(), raw_jid: jid.into(), media: Some(media.to_string()), ..Default::default() };
            running.state.store.add_message(&message, false).unwrap();
            std::fs::write(media::media_file(&cache, jid, id, mimetype), "<script>alert(1)</script>").unwrap();
            let draft = PendingDraftIn { text: String::new(), quoted_id: None, media: Some(PendingDraftMedia { body: b"<script>alert(1)</script>".to_vec(), mimetype: mimetype.into(), file_name: "anexo".into() }), source: "teste".into() };
            running.state.store.set_pending_draft(jid, &draft, Some(1)).unwrap();
            let media = format!("/api/media/{url_jid}/{id}");
            let how = if inline { "inline" } else { "attachment" };
            // O pedido parcial é o do vídeo e do áudio: leva os mesmos cabeçalhos.
            for (path, range) in [(media.clone(), ""), (media.clone(), "Range: bytes=0-3\r\n"), (format!("{media}/anexo.pdf"), ""), (format!("/api/chats/{url_jid}/pending-draft/media"), "")] {
                let head = raw(running.port, "GET", &path, range).await.split("\r\n\r\n").next().unwrap_or_default().to_lowercase() + "\r\n";
                assert!(head.starts_with(if range.is_empty() { "http/1.1 200" } else { "http/1.1 206" }), "{mimetype} em {path}: {head}");
                assert!(head.contains(&format!("\r\ncontent-type: {served}\r\n")), "{mimetype} em {path}: {head}");
                assert!(head.contains(&format!("\r\ncontent-disposition: {how}; filename*=utf-8''anexo")), "{mimetype} em {path}: {head}");
                assert_eq!(head.contains("content-security-policy: sandbox"), served != "application/pdf", "{mimetype} em {path}: {head}");
                assert!(head.contains("x-content-type-options: nosniff"), "{mimetype} em {path}: {head}");
            }
            let download = raw(running.port, "GET", &format!("{media}?download=2"), "").await.to_lowercase();
            assert!(download.contains("content-disposition: attachment"), "{mimetype} com download: {download}");
        }
        running.shutdown().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Pedido HTTP/1.1 cru (o servidor não tem cliente HTTP nas dependências): devolve status e corpo.
    async fn call(port: u16, method: &str, path: &str) -> (u16, String) {
        let text = raw(port, method, path, "").await;
        let status = text.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        (status, text.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default())
    }

    /// A resposta inteira, com a linha de status e os cabeçalhos.
    async fn raw(port: u16, method: &str, path: &str, extra: &str) -> String {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let body = if method == "GET" { "" } else { "{}" };
        let req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}", body.len());
        s.write_all(req.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        if path == "/api/events" {
            // SSE não termina: basta o cabeçalho.
            let mut head = [0u8; 64];
            let n = s.read(&mut head).await.unwrap();
            raw.extend_from_slice(&head[..n]);
        } else {
            tokio::time::timeout(Duration::from_secs(20), s.read_to_end(&mut raw)).await.expect("rota demorou demais").unwrap();
        }
        String::from_utf8_lossy(&raw).into_owned()
    }

    /// Trava de paridade: as rotas e as chaves de topo do `/api/state` de `tests/api-contract.json` (o mesmo
    /// contrato que `tests/api-contract.test.ts` confere no Node). Rota do Node que falta aqui quebra este teste.
    #[tokio::test]
    async fn contrato_de_paridade() {
        let contract: serde_json::Value = serde_json::from_str(include_str!("../../../tests/api-contract.json")).unwrap();
        let dir = std::env::temp_dir().join(format!("inbox-contrato-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = Config { port: 0, data_dir: dir.clone(), dist_dir: dir.join("dist"), wa_disabled: true, mcp_entry: None, mcp_file: dir.join("mcp.json"), audio: None, camera: None, lock: None, chat_lock: None };
        let running = start(cfg).await.unwrap();
        let port = running.port;
        let (status, body) = call(port, "GET", "/api/state").await;
        assert_eq!(status, 200);
        let state: serde_json::Value = serde_json::from_str(&body).unwrap();
        let keys: Vec<&str> = state.as_object().unwrap().keys().map(String::as_str).collect();
        let expected: Vec<&str> = contract["stateKeys"].as_array().unwrap().iter().map(|k| k.as_str().unwrap()).collect();
        assert_eq!(keys, expected, "chaves de topo do /api/state diferentes do contrato");
        let mut missing = Vec::new();
        for route in contract["routes"].as_array().unwrap() {
            let route = route.as_str().unwrap();
            let (method, path) = route.split_once(' ').unwrap();
            // Registrar/remover o MCP roda o `claude mcp add/remove` de verdade: no PC do Renan, chamar a rota aqui
            // apagaria o registro real. Só confere que o roteador as conhece.
            if path.starts_with("/api/mcp/") && method == "POST" {
                if !include_str!("routes.rs").contains(&format!("\"{path}\"")) {
                    missing.push(route.to_string());
                }
                continue;
            }
            let url = path.replace(":jid", "5511900000000%40s.whatsapp.net").replace(":id", "X1");
            let (status, body) = call(port, method, &url).await;
            if status == 0 || (status == 404 && body.contains("Rota não encontrada")) || body.contains("Rota de IA desconhecida") {
                missing.push(route.to_string());
            }
        }
        running.shutdown().await;
        let _ = std::fs::remove_dir_all(&dir);
        assert!(missing.is_empty(), "rotas do contrato que o servidor Rust não atende: {missing:?}");
    }

    /// Histórico de ligações: lê o banco mesmo com o WhatsApp desligado.
    #[tokio::test]
    async fn historico_de_ligacoes_pela_rota() {
        let dir = std::env::temp_dir().join(format!("inbox-historico-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = inbox_core::Store::open(dir.join("inbox.db").to_str().unwrap()).unwrap();
        let jid = "5521900000001@s.whatsapp.net";
        for (id, at, text) in [("feita", 1000, "Chamada de voz · 9 s"), ("perdida", 2000, "Chamada de voz perdida")] {
            let msg = inbox_core::inputs::IncomingMessage {
                chat_jid: jid.into(), id: id.into(), at, text: text.into(), kind: "call".into(), raw_jid: jid.into(), from_me: id == "feita", ..Default::default()
            };
            store.add_message(&msg, true).unwrap();
        }
        drop(store);
        let cfg = Config { port: 0, data_dir: dir.clone(), dist_dir: dir.join("dist"), wa_disabled: true, mcp_entry: None, mcp_file: dir.join("mcp.json"), audio: None, camera: None, lock: None, chat_lock: None };
        let running = start(cfg).await.unwrap();
        let ids = async |path: &str| {
            let (status, body) = call(running.port, "GET", path).await;
            assert_eq!(status, 200, "{body}");
            let page: serde_json::Value = serde_json::from_str(&body).unwrap();
            page["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(ids("/api/calls/history").await, ["perdida", "feita"]);
        assert_eq!(ids("/api/calls/history?missed=1").await, ["perdida"]);
        assert_eq!(ids("/api/calls/history?before=2000:2").await, ["feita"]);
        assert_eq!(call(running.port, "GET", "/api/calls/history?before=ontem").await.0, 400);
        running.shutdown().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
