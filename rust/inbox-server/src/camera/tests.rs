use std::sync::atomic::AtomicUsize;

use inbox_core::call_camera::{CameraDevice, CameraStream, FakeCamera};
use inbox_core::calls::{Call, CallDirection, CallPhase};
use tokio::net::TcpStream;
use tokio_stream::StreamExt;
use tokio_tungstenite::tungstenite::{Error, Message as Msg, client::IntoClientRequest};
use tokio_tungstenite::{WebSocketStream, client_async};

use super::*;
use crate::group_tests::FakeWa;
use crate::password::test_password;
use crate::{Config, Running, start_with};

type Socket = WebSocketStream<TcpStream>;

struct Rig {
    server: Running,
    opened: Arc<AtomicUsize>,
    released: Arc<AtomicUsize>,
}

fn cameras() -> FakeCamera {
    FakeCamera::new(&[("a", "Primeira"), ("b", "Segunda"), ("ocupada", "Em uso")])
}

async fn server(name: &str, preview: Option<Arc<Preview>>, wa: Arc<FakeWa>) -> Running {
    let dir = std::env::temp_dir().join(format!("inbox-camera-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let config = Config { port: 0, data_dir: dir.clone(), dist_dir: dir.join("dist"), wa_disabled: true, mcp_entry: None, mcp_file: dir.join("mcp.json"), audio: None, camera: preview, lock: None };
    start_with(config, Some(wa)).await.unwrap()
}

async fn rig_with(name: &str, fake: FakeCamera, limit: Duration) -> Rig {
    let (opened, released) = (fake.opened.clone(), fake.released.clone());
    let server = server(name, Some(Preview::new(Arc::new(fake), limit)), Arc::default()).await;
    Rig { server, opened, released }
}

async fn rig(name: &str) -> Rig {
    rig_with(name, cameras(), PREVIEW_LIMIT).await
}

impl Rig {
    fn counts(&self) -> (usize, usize) {
        (self.opened.load(Ordering::SeqCst), self.released.load(Ordering::SeqCst))
    }

    /// A câmera é solta na thread dela, logo depois de a conexão acabar.
    async fn released(&self, n: usize) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while self.released.load(Ordering::SeqCst) < n {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("câmera não foi solta: {:?}", self.counts()));
    }
}

/// Abre a prévia com estes cabeçalhos; na recusa, o status.
async fn connect(port: u16, id: &str, headers: &[(&'static str, &str)]) -> Result<Socket, u16> {
    let mut req = format!("ws://127.0.0.1:{port}/api/calls/camera?id={id}").into_client_request().unwrap();
    for (name, value) in headers {
        req.headers_mut().insert(*name, value.parse().unwrap());
    }
    let tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    match client_async(req, tcp).await {
        Ok((socket, _)) => Ok(socket),
        Err(Error::Http(res)) => Err(res.status().as_u16()),
        Err(e) => panic!("{e}"),
    }
}

async fn page(s: &Running, id: &str) -> Result<Socket, u16> {
    connect(s.port, id, &[("origin", &format!("http://127.0.0.1:{}", s.port))]).await
}

async fn ask(socket: &mut Socket) {
    futures_util::SinkExt::send(socket, Msg::text("0")).await.unwrap();
}

async fn receive(socket: &mut Socket) -> Option<Msg> {
    tokio::time::timeout(Duration::from_secs(5), socket.next()).await.expect("o servidor não respondeu")?.ok()
}

/// Pede e devolve o número do quadro, no formato do vídeo recebido.
async fn frame(socket: &mut Socket) -> u32 {
    ask(socket).await;
    let Some(Msg::Binary(b)) = receive(socket).await else { panic!("esperava um quadro") };
    let head: [u32; 4] = std::array::from_fn(|i| u32::from_le_bytes(b[i * 4..][..4].try_into().unwrap()));
    assert_eq!((&head[..3], b.len()), (&[640, 480, 0][..], 16 + 640 * 480 * 3 / 2));
    head[3]
}

/// O motivo que o servidor manda antes de fechar (quadros pendentes são pulados).
async fn reason(socket: &mut Socket) -> Option<String> {
    let mut why = None;
    while let Some(message) = receive(socket).await {
        match message {
            Msg::Text(text) => why = Some(text.to_string()),
            Msg::Close(_) => break,
            _ => {}
        }
    }
    why
}

async fn get(s: &Running, path: &str) -> (u16, serde_json::Value) {
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().proxy(None).http_status_as_error(false).build());
    let url = format!("http://127.0.0.1:{}{path}", s.port);
    tokio::task::spawn_blocking(move || {
        let mut res = agent.get(url).call().unwrap();
        (res.status().as_u16(), res.body_mut().read_json().unwrap_or_default())
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn lista_as_cameras_sem_ligar_nenhuma() {
    let r = rig("lista").await;
    let (status, body) = get(&r.server, "/api/calls/cameras").await;
    assert_eq!((status, &body["cameras"][1]), (200, &json!({ "id": "b", "name": "Segunda" })));
    assert_eq!(r.counts(), (0, 0));
    r.server.shutdown().await;

    let without = server("sem-recurso", None, Arc::default()).await;
    assert_eq!(get(&without, "/api/calls/cameras").await.0, 404);
    assert_eq!(page(&without, "a").await.err(), Some(404));
    without.shutdown().await;
}

#[tokio::test]
async fn a_camera_so_fica_ligada_enquanto_ha_conexao() {
    let r = rig("conexao").await;
    let mut socket = page(&r.server, "b").await.unwrap();
    let first = frame(&mut socket).await;
    assert!(frame(&mut socket).await > first);
    assert_eq!(r.counts(), (1, 0));
    assert_eq!(page(&r.server, "a").await.err(), Some(409), "uma prévia por vez");
    drop(socket);
    r.released(1).await;
    // A que sumiu cai na primeira.
    let mut socket = page(&r.server, "nao-existe").await.unwrap();
    frame(&mut socket).await;
    assert_eq!(r.counts(), (2, 1));
    socket.close(None).await.unwrap();
    r.released(2).await;
    r.server.shutdown().await;
}

#[tokio::test]
async fn so_a_pagina_desta_conta_abre_e_bloquear_fecha() {
    let r = rig("travas").await;
    let s = &r.server;
    let own = format!("http://localhost:{}", s.port);
    assert_eq!(connect(s.port, "a", &[]).await.err(), Some(403), "sem Origin");
    for origin in ["https://mau.example", "null", &format!("https://127.0.0.1:{}", s.port)] {
        assert_eq!(connect(s.port, "a", &[("origin", origin)]).await.err(), Some(403), "{origin}");
    }
    assert_eq!(connect(s.port, "a", &[("x-inbox-token", &s.token), ("origin", &own)]).await.err(), Some(404));
    assert_eq!(r.counts(), (0, 0), "recusa não liga a câmera");

    let mut socket = page(s, "a").await.unwrap();
    frame(&mut socket).await;
    s.state.lock.set_password(&String::new(), &test_password()).unwrap();
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().proxy(None).build());
    let url = format!("http://127.0.0.1:{}/api/lock/lock", s.port);
    tokio::task::spawn_blocking(move || agent.post(url).header("content-type", "application/json").send("{}").unwrap()).await.unwrap();
    assert_eq!(reason(&mut socket).await, None);
    r.released(1).await;
    assert_eq!(page(s, "a").await.err(), Some(423));
    r.server.shutdown().await;
}

#[tokio::test]
async fn fecha_sozinha_no_prazo() {
    let r = rig_with("prazo", cameras(), Duration::from_millis(300)).await;
    let mut socket = page(&r.server, "a").await.unwrap();
    frame(&mut socket).await;
    assert_eq!(reason(&mut socket).await.as_deref(), Some(EXPIRED));
    r.released(1).await;
    r.server.shutdown().await;
}

#[tokio::test]
async fn sem_camera_ou_sem_abrir_diz_o_motivo_e_nada_fica_preso() {
    let r = rig("falha").await;
    for _ in 0..2 {
        let mut socket = page(&r.server, "ocupada").await.unwrap();
        assert_eq!(reason(&mut socket).await.as_deref(), Some(FAILED));
    }
    assert_eq!(r.counts(), (0, 0));
    r.server.shutdown().await;

    let r = rig_with("nenhuma", FakeCamera::new(&[]), PREVIEW_LIMIT).await;
    let mut socket = page(&r.server, "a").await.unwrap();
    assert_eq!(reason(&mut socket).await.as_deref(), Some(NONE));
    r.server.shutdown().await;
}

/// Câmera que entrega um quadro e é desconectada.
struct Unplugged;

impl CallCamera for Unplugged {
    fn devices(&self) -> Vec<CameraDevice> {
        cameras().devices
    }
    fn open(&self, _id: &str) -> anyhow::Result<Box<dyn CameraStream>> {
        Ok(Box::new(Once(true)))
    }
}

struct Once(bool);

impl CameraStream for Once {
    fn read(&mut self) -> anyhow::Result<Option<Frame>> {
        anyhow::ensure!(std::mem::take(&mut self.0), "desconectada");
        Ok(Some(Frame { width: 2, height: 2, rotation: 0, seq: 0, i420: vec![0; 6] }))
    }
}

#[tokio::test]
async fn camera_que_para_avisa_e_fecha() {
    let server = server("parou", Some(Preview::new(Arc::new(Unplugged), PREVIEW_LIMIT)), Arc::default()).await;
    let mut socket = page(&server, "a").await.unwrap();
    assert_eq!(reason(&mut socket).await.as_deref(), Some(LOST));
    server.shutdown().await;
}

#[tokio::test]
async fn durante_uma_chamada_nao_abre() {
    let wa = Arc::new(FakeWa::default());
    let fake = cameras();
    let opened = fake.opened.clone();
    let server = server("chamada", Some(Preview::new(Arc::new(fake), PREVIEW_LIMIT)), wa.clone()).await;
    let jid = "1@s.whatsapp.net".to_string();
    let call = Call { id: "c1".into(), peer: jid.clone(), chat_jid: jid, name: None, direction: CallDirection::In, state: CallPhase::Ringing, muted: false, started_at: None, end_reason: None, video: false, peer_camera_off: false };
    *wa.call.lock().unwrap() = Some(call);
    assert_eq!(page(&server, "a").await.err(), Some(409));
    assert_eq!(opened.load(Ordering::SeqCst), 0);
    server.shutdown().await;
}
