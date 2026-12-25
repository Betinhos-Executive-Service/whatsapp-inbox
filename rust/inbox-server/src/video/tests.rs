use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_stream::StreamExt;
use tokio_tungstenite::tungstenite::{Error, Message as Msg, client::IntoClientRequest};
use tokio_tungstenite::{WebSocketStream, client_async};

use super::*;
use crate::Running;
use crate::group_tests::{FakeWa, server};
use crate::password::test_password;

type Socket = WebSocketStream<TcpStream>;
type Camera = watch::Sender<Option<Arc<Frame>>>;

fn frame(seq: u32) -> Option<Arc<Frame>> {
    Some(Arc::new(Frame { width: 640, height: 480, rotation: 0, seq, i420: vec![seq as u8; 640 * 480 * 3 / 2] }))
}

/// Chamada nova com vídeo no WhatsApp falso.
fn ring(wa: &FakeWa) -> Camera {
    let (camera, frames) = watch::channel(None);
    *wa.video.lock().unwrap() = Some(frames);
    camera
}

async fn rig(name: &str) -> (Running, Arc<FakeWa>, Camera) {
    let wa = Arc::new(FakeWa::default());
    let (running, _) = server(&format!("video-{name}"), Some(wa.clone())).await;
    running.state.store.set_setting("prefs", Some(r#"{"videoCalls":true}"#)).unwrap();
    let camera = ring(&wa);
    (running, wa, camera)
}

/// Abre o WebSocket com estes cabeçalhos; na recusa, o status.
async fn connect(s: &Running, headers: &[(&'static str, &str)]) -> Result<Socket, u16> {
    let mut req = format!("ws://127.0.0.1:{}/api/calls/video", s.port).into_client_request().unwrap();
    for (name, value) in headers {
        req.headers_mut().insert(*name, value.parse().unwrap());
    }
    let tcp = TcpStream::connect(("127.0.0.1", s.port)).await.unwrap();
    match client_async(req, tcp).await {
        Ok((socket, _)) => Ok(socket),
        Err(Error::Http(res)) => Err(res.status().as_u16()),
        Err(e) => panic!("{e}"),
    }
}

async fn page(s: &Running) -> Result<Socket, u16> {
    connect(s, &[("origin", &format!("http://127.0.0.1:{}", s.port))]).await
}

async fn ask(socket: &mut Socket, width: &str) {
    futures_util::SinkExt::send(socket, Msg::text(width)).await.unwrap();
}

/// Próximo quadro: cabeçalho e I420. `None` quando o servidor fecha.
async fn next(socket: &mut Socket) -> Option<([u32; 4], Vec<u8>)> {
    match tokio::time::timeout(Duration::from_secs(5), socket.next()).await.expect("o servidor não respondeu") {
        Some(Ok(Msg::Binary(b))) => {
            let (head, i420) = b.split_at(16);
            Some((std::array::from_fn(|i| u32::from_le_bytes(head[i * 4..][..4].try_into().unwrap())), i420.to_vec()))
        }
        _ => None,
    }
}

async fn silent(socket: &mut Socket) -> bool {
    tokio::time::timeout(Duration::from_millis(200), socket.next()).await.is_err()
}

#[tokio::test]
async fn so_a_pagina_desta_conta_abre() {
    let (s, _wa, _camera) = rig("origem").await;
    let (other, _wa2, _camera2) = rig("outra-conta").await;
    let own = format!("http://localhost:{}", s.port);
    let sibling = format!("http://127.0.0.1:{}", other.port);
    assert_eq!(connect(&s, &[]).await.err(), Some(403), "sem Origin");
    for origin in ["https://mau.example", "null", &sibling, &format!("https://127.0.0.1:{}", s.port)] {
        assert_eq!(connect(&s, &[("origin", origin)]).await.err(), Some(403), "{origin}");
    }
    assert_eq!(connect(&s, &[("x-inbox-token", &s.token)]).await.err(), Some(404));
    assert_eq!(connect(&s, &[("x-inbox-token", &s.token), ("origin", &own)]).await.err(), Some(404));
    assert!(connect(&s, &[("origin", &own)]).await.is_ok());
    s.shutdown().await;
    other.shutdown().await;
}

#[tokio::test]
async fn sem_chamada_ou_com_a_opcao_desligada_nao_abre() {
    let (s, wa, _camera) = rig("desligada").await;
    s.state.store.set_setting("prefs", None).unwrap();
    assert_eq!(page(&s).await.err(), Some(409));
    s.state.store.set_setting("prefs", Some(r#"{"videoCalls":true}"#)).unwrap();
    *wa.video.lock().unwrap() = None;
    assert_eq!(page(&s).await.err(), Some(409));
    s.shutdown().await;
}

#[tokio::test]
async fn pagina_lenta_recebe_o_mais_novo_no_tamanho_pedido() {
    let (s, _wa, camera) = rig("quadros").await;
    let mut socket = page(&s).await.unwrap();
    camera.send_replace(frame(1));
    assert!(silent(&mut socket).await, "sem pedido não sai quadro");
    ask(&mut socket, "0").await;
    assert_eq!(next(&mut socket).await, Some(([640, 480, 0, 1], vec![1; 640 * 480 * 3 / 2])));
    // Enquanto a página desenha chegam mais 59: ela recebe só o último.
    for n in 2..=60 {
        camera.send_replace(frame(n));
    }
    ask(&mut socket, "320").await;
    assert_eq!(next(&mut socket).await, Some(([320, 240, 0, 60], vec![60; 320 * 240 * 3 / 2])));
    // Nenhum novo: espera em vez de repetir.
    ask(&mut socket, "320").await;
    assert!(silent(&mut socket).await);
    camera.send_replace(frame(61));
    assert_eq!(next(&mut socket).await.unwrap().0[3], 61);
    s.shutdown().await;
}

#[tokio::test]
async fn fim_da_chamada_fecha_e_a_seguinte_comeca_limpa() {
    let (s, wa, camera) = rig("fim").await;
    let mut socket = page(&s).await.unwrap();
    camera.send_replace(frame(7));
    *wa.video.lock().unwrap() = None;
    drop(camera);
    assert_eq!(next(&mut socket).await, None, "fecha mesmo sem pedido pendente");

    let camera = ring(&wa);
    let mut socket = page(&s).await.unwrap();
    ask(&mut socket, "0").await;
    assert!(silent(&mut socket).await, "nada da chamada anterior");
    camera.send_replace(frame(1));
    assert_eq!(next(&mut socket).await.unwrap().0[3], 1);
    s.shutdown().await;
}

#[tokio::test]
async fn bloquear_o_app_fecha_e_recusa() {
    let (s, _wa, camera) = rig("bloqueio").await;
    let mut socket = page(&s).await.unwrap();
    s.state.lock.set_password(&String::new(), &test_password()).unwrap();
    camera.send_replace(frame(1));
    ask(&mut socket, "0").await;
    assert!(next(&mut socket).await.is_some(), "só ter senha não fecha");
    ask(&mut socket, "0").await;
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().proxy(None).build());
    let url = format!("http://127.0.0.1:{}/api/lock/lock", s.port);
    tokio::task::spawn_blocking(move || agent.post(url).header("content-type", "application/json").send("{}").unwrap()).await.unwrap();
    assert_eq!(next(&mut socket).await, None);
    assert_eq!(page(&s).await.err(), Some(423));
    s.shutdown().await;
}

/// A imagem mostra quem é: de conversa trancada só sai com a pasta aberta, e para quando ela fecha.
#[tokio::test]
async fn chamada_de_trancada_so_mostra_o_video_com_a_pasta_aberta() {
    use inbox_core::calls::{Call, CallDirection, CallPhase};
    let (s, wa, camera) = rig("trancada").await;
    let jid = "5511900000000@s.whatsapp.net";
    s.state.store.set_locked(jid, true).unwrap();
    let call = Call { id: "1".into(), peer: jid.into(), chat_jid: jid.into(), name: Some("Nome".into()), direction: CallDirection::In, state: CallPhase::Active, muted: false, started_at: None, end_reason: None, video: true, peer_camera_off: true };
    *wa.call.lock().unwrap() = Some(call.clone());
    let folder = |open: bool| *s.state.folder.lock().unwrap() = s.state.lock.unlocked_period().filter(|_| open);

    assert_eq!(page(&s).await.err(), Some(409));
    let hidden = s.state.call_view(&call, true).unwrap();
    assert!(hidden.get("video").is_none() && hidden.get("peerCameraOff").is_none(), "{hidden}");
    assert_eq!(s.state.call_view(&call, false).unwrap()["video"], true);

    folder(true);
    let mut socket = page(&s).await.unwrap();
    camera.send_replace(frame(1));
    ask(&mut socket, "0").await;
    assert!(next(&mut socket).await.is_some());
    ask(&mut socket, "0").await;
    folder(false);
    camera.send_replace(frame(2));
    assert_eq!(next(&mut socket).await, None);
    assert_eq!(page(&s).await.err(), Some(409));

    // Chamada de conversa comum não depende da pasta.
    s.state.store.set_locked(jid, false).unwrap();
    assert!(page(&s).await.is_ok());
    s.shutdown().await;
}

/// Outro método na rota responde como rota inexistente: o MCP não distingue uma da outra.
#[tokio::test]
async fn outro_metodo_responde_como_rota_inexistente() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (s, _wa, _camera) = rig("metodo").await;
    let mut answers = vec![];
    for path in ["/api/calls/video", "/api/calls/camera", "/api/calls/nada"] {
        let mut tcp = TcpStream::connect(("127.0.0.1", s.port)).await.unwrap();
        let head = format!("POST {path} HTTP/1.1\r\nhost: 127.0.0.1:{}\r\nx-inbox-token: {}\r\ncontent-type: application/json\r\n", s.port, s.token);
        tcp.write_all(format!("{head}content-length: 2\r\nconnection: close\r\n\r\n{{}}").as_bytes()).await.unwrap();
        let mut answer = String::new();
        tcp.read_to_string(&mut answer).await.unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        answers.push((head.lines().next().unwrap().to_owned(), body.to_owned()));
    }
    assert_eq!([&answers[0], &answers[1]], [&answers[2]; 2]);
    assert!(answers[0].0.contains("404"), "{answers:?}");
    s.shutdown().await;
}

#[test]
fn reduz_pela_media_e_conta_a_rotacao() {
    let f = Frame { width: 4, height: 4, rotation: 0, seq: 9, i420: vec![0, 10, 100, 110, 20, 30, 120, 130, 1, 1, 5, 5, 1, 1, 5, 5, 8, 8, 8, 8, 4, 4, 4, 4] };
    let small = encode(&f, 2);
    assert_eq!(small[..16], [2, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0]);
    assert_eq!(small[16..], [15, 115, 1, 5, 8, 4]);
    // Maior que a imagem não aumenta.
    assert_eq!(encode(&f, 1000), encode(&f, 0));
    // Deitada: a largura mostrada é a altura do quadro.
    let phone = Frame { width: 640, height: 480, rotation: 1, seq: 1, i420: vec![0; 640 * 480 * 3 / 2] };
    let sent = encode(&phone, 240);
    assert_eq!((sent[..8].to_vec(), sent.len()), ([320u32.to_le_bytes(), 240u32.to_le_bytes()].concat(), 16 + 320 * 240 * 3 / 2));
}
