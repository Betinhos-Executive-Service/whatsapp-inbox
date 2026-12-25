use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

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
    let config = Config { port: 0, data_dir: dir.clone(), dist_dir: dir.join("dist"), wa_disabled: true, mcp_entry: None, mcp_file: dir.join("mcp.json"), audio: None, camera: preview, lock: None, chat_lock: None };
    start_with(config, Some(wa)).await.unwrap()
}

async fn rig_with(name: &str, fake: FakeCamera, limit: Duration) -> Rig {
    let (opened, released) = (fake.opened.clone(), fake.released.clone());
    let server = server(name, Some(Preview::new(Arc::new(fake), limit, PREVIEW_IDLE)), Arc::default()).await;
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
    get_with(s, path, &[]).await
}

async fn get_with(s: &Running, path: &str, headers: &[(&'static str, &str)]) -> (u16, serde_json::Value) {
    let headers: Vec<(&'static str, String)> = headers.iter().map(|(name, value)| (*name, (*value).to_owned())).collect();
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().proxy(None).http_status_as_error(false).build());
    let url = format!("http://127.0.0.1:{}{path}", s.port);
    tokio::task::spawn_blocking(move || {
        let mut res = headers.iter().fold(agent.get(url), |req, (name, value)| req.header(*name, value)).call().unwrap();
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
        assert_eq!(reason(&mut socket).await.as_deref(), Some(CAMERA_FAILED));
    }
    assert_eq!(r.counts(), (0, 0));
    r.server.shutdown().await;

    let r = rig_with("nenhuma", FakeCamera::new(&[]), PREVIEW_LIMIT).await;
    let mut socket = page(&r.server, "a").await.unwrap();
    assert_eq!(reason(&mut socket).await.as_deref(), Some(inbox_core::call_camera::CAMERA_NONE));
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
    let server = server("parou", Some(Preview::new(Arc::new(Unplugged), PREVIEW_LIMIT, PREVIEW_IDLE)), Arc::default()).await;
    let mut socket = page(&server, "a").await.unwrap();
    assert_eq!(reason(&mut socket).await.as_deref(), Some(CAMERA_LOST));
    server.shutdown().await;
}

#[tokio::test]
async fn durante_uma_chamada_nao_abre() {
    let wa = Arc::new(FakeWa::default());
    let fake = cameras();
    let opened = fake.opened.clone();
    let server = server("chamada", Some(Preview::new(Arc::new(fake), PREVIEW_LIMIT, PREVIEW_IDLE)), wa.clone()).await;
    let jid = "1@s.whatsapp.net".to_string();
    let call = Call { id: "c1".into(), peer: jid.clone(), chat_jid: jid, name: None, direction: CallDirection::In, state: CallPhase::Ringing, muted: false, started_at: None, end_reason: None, video: false, peer_camera_off: false, camera: inbox_core::calls::OwnCamera::Off, camera_reason: None, video_request: None };
    *wa.call.lock().unwrap() = Some(call);
    assert_eq!(page(&server, "a").await.err(), Some(409));
    assert_eq!(opened.load(Ordering::SeqCst), 0);
    server.shutdown().await;
}

/// A chamada pede a câmera (de qualquer conta): a prévia fecha dizendo por quê, e a vez fica com a chamada.
#[tokio::test]
async fn a_chamada_tira_a_camera_da_previa() {
    let fake = cameras();
    let released = fake.released.clone();
    let preview = Preview::new(Arc::new(fake), PREVIEW_LIMIT, PREVIEW_IDLE);
    let server = server("cede", Some(preview.clone()), Arc::default()).await;
    let mut socket = page(&server, "a").await.unwrap();
    frame(&mut socket).await;
    let claim = preview.shared().claim();
    let camera = preview.shared();
    let turn = tokio::task::spawn_blocking(move || camera.wait_turn(Duration::from_secs(5), || true)).await.unwrap();
    assert!(turn.is_some());
    assert_eq!(released.load(Ordering::SeqCst), 1, "a vez só vem com a câmera solta");
    assert_eq!(reason(&mut socket).await.as_deref(), Some(TAKEN));
    // Com a vez livre, só a chamada que quer a câmera ainda recusa a prévia.
    drop(turn);
    assert_eq!(page(&server, "a").await.err(), Some(409));
    drop(claim);
    assert!(page(&server, "a").await.is_ok());
    server.shutdown().await;
}

/// Correção 9: a chamada segura a câmera até o fim, e a tela precisa da lista para trocar.
#[tokio::test]
async fn durante_a_chamada_a_lista_e_a_que_a_abertura_leu() {
    let preview = Preview::new(Arc::new(cameras()), PREVIEW_LIMIT, PREVIEW_IDLE);
    let server = server("lista-chamada", Some(preview.clone()), Arc::default()).await;
    let camera = preview.shared();
    let _claim = camera.claim();
    let _turn = camera.turn(Duration::ZERO).await.unwrap();
    // Abrindo: a lista chega assim que a abertura a ler.
    let (listed, ()) = tokio::join!(get(&server, "/api/calls/cameras"), async {
        tokio::time::sleep(HANDOVER / 3).await;
        drop(camera.open(None).unwrap());
    });
    assert_eq!(listed.1["cameras"].as_array().unwrap().len(), 3);
    let start = std::time::Instant::now();
    assert_eq!(get(&server, "/api/calls/cameras").await.1, listed.1);
    assert!(start.elapsed() < HANDOVER, "não espera a vez");
    server.shutdown().await;
}

/// Correção 12: a prévia não mostra a chamada; uma de conversa trancada que toca não a fecha.
#[tokio::test]
async fn chamada_de_trancada_que_toca_nao_fecha_a_previa() {
    let wa = Arc::new(FakeWa::default());
    let server = server("trancada", Some(Preview::new(Arc::new(cameras()), PREVIEW_LIMIT, PREVIEW_IDLE)), wa.clone()).await;
    let mut socket = page(&server, "a").await.unwrap();
    frame(&mut socket).await;
    let jid = "5511900000001@s.whatsapp.net".to_string();
    server.state.store.set_locked(&jid, true).unwrap();
    *wa.call.lock().unwrap() = Some(Call { id: "c1".into(), peer: jid.clone(), chat_jid: jid, name: None, direction: CallDirection::In, state: CallPhase::Ringing, muted: false, started_at: None, end_reason: None, video: false, peer_camera_off: false, camera: inbox_core::calls::OwnCamera::Off, camera_reason: None, video_request: None });
    assert!(server.state.call_video_hidden());
    for _ in 0..3 {
        frame(&mut socket).await;
    }
    server.shutdown().await;
}

/// Trava o app como a página faria.
async fn lock(s: &Running) {
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().proxy(None).build());
    let url = format!("http://127.0.0.1:{}/api/lock/lock", s.port);
    tokio::task::spawn_blocking(move || agent.post(url).header("content-type", "application/json").send("{}").unwrap()).await.unwrap();
}

#[tokio::test]
async fn reconectar_logo_depois_de_sair_espera_a_camera_ser_solta() {
    let r = rig("vez").await;
    for _ in 0..3 {
        let mut socket = page(&r.server, "a").await.unwrap();
        frame(&mut socket).await;
        drop(socket);
    }
    r.released(3).await;
    assert_eq!(r.counts(), (3, 3));
    r.server.shutdown().await;
}

#[tokio::test]
async fn bloquear_durante_a_espera_da_vez_nao_liga_a_camera() {
    let r = rig("espera").await;
    let s = &r.server;
    s.state.lock.set_password(&String::new(), &test_password()).unwrap();
    let mut first = page(s, "a").await.unwrap();
    frame(&mut first).await;
    let (second, ()) = tokio::join!(page(s, "b"), async {
        tokio::time::sleep(HANDOVER / 3).await;
        lock(s).await;
    });
    assert_eq!(second.err(), Some(423));
    r.released(1).await;
    assert_eq!(r.counts(), (1, 1));
    r.server.shutdown().await;
}

#[tokio::test]
async fn pagina_que_para_de_pedir_perde_a_previa() {
    let fake = cameras();
    let released = fake.released.clone();
    let server = server("ociosa", Some(Preview::new(Arc::new(fake), PREVIEW_LIMIT, Duration::from_millis(300))), Arc::default()).await;
    let mut socket = page(&server, "a").await.unwrap();
    // Pedindo, segue aberta além do prazo.
    for _ in 0..12 {
        frame(&mut socket).await;
    }
    assert_eq!(reason(&mut socket).await, None);
    tokio::time::timeout(Duration::from_secs(5), async {
        while released.load(Ordering::SeqCst) < 1 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("câmera não foi solta");
    server.shutdown().await;
}

/// Lista que muda, como quando se liga ou desliga uma câmera.
#[derive(Clone)]
struct Hotplug(Arc<Mutex<FakeCamera>>);

impl CallCamera for Hotplug {
    fn devices(&self) -> Vec<CameraDevice> {
        self.0.lock().unwrap().devices()
    }
    fn open(&self, id: &str) -> anyhow::Result<Box<dyn CameraStream>> {
        self.0.lock().unwrap().open(id)
    }
}

#[tokio::test]
async fn com_previa_aberta_a_lista_e_a_ultima_lida() {
    let camera = Hotplug(Arc::new(Mutex::new(FakeCamera::new(&[("a", "Primeira")]))));
    let server = server("lista-previa", Some(Preview::new(Arc::new(camera.clone()), PREVIEW_LIMIT, PREVIEW_IDLE)), Arc::default()).await;
    let names = async || {
        let (status, body) = get(&server, "/api/calls/cameras").await;
        assert_eq!(status, 200);
        body["cameras"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(names().await, ["a"]);
    let mut socket = page(&server, "a").await.unwrap();
    frame(&mut socket).await;
    *camera.0.lock().unwrap() = FakeCamera::new(&[("b", "Segunda")]);
    assert_eq!(names().await, ["a"], "não enumera com a câmera em uso");
    drop(socket);
    assert_eq!(names().await, ["b"]);
    server.shutdown().await;
}

#[tokio::test]
async fn a_lista_recusa_outro_site() {
    let r = rig("lista-site").await;
    let s = &r.server;
    let own = format!("http://localhost:{}", s.port);
    for headers in [&[("sec-fetch-site", "cross-site")][..], &[("sec-fetch-site", "same-site")], &[("sec-fetch-site", "none")], &[("origin", "https://mau.example")], &[("origin", "null")], &[("sec-fetch-site", "same-origin"), ("origin", "https://mau.example")]] {
        assert_eq!(get_with(s, "/api/calls/cameras", headers).await.0, 403, "{headers:?}");
    }
    for headers in [&[][..], &[("sec-fetch-site", "same-origin")], &[("origin", own.as_str())]] {
        assert_eq!(get_with(s, "/api/calls/cameras", headers).await.0, 200, "{headers:?}");
    }
    r.server.shutdown().await;
}
