//! ENSAIO: servidor local que faz o caminho inteiro do vídeo recebido (codifica → RTP/SRTP da 0.8.0 →
//! decodifica) no ritmo pedido e empurra cada quadro por WebSocket binário. `quadros <porta> <pasta da página>`.
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::sse::{Event, Sse};
use axum::response::{Html, IntoResponse};
use axum::routing::{get, post};
use ensaio_video::{Quadro, codificador, dois_lados};
use tokio::sync::{broadcast, watch};

fn agora_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64() * 1e3
}

/// Cabeçalho de 16 bytes: número, quadro-chave, hora da "captura" (ms). Depois I420 ou a unidade H.264.
fn mensagem(n: u32, chave: bool, t: f64, dados: &[u8]) -> Bytes {
    let mut m = Vec::with_capacity(16 + dados.len());
    m.extend_from_slice(&n.to_le_bytes());
    m.extend_from_slice(&u32::from(chave).to_le_bytes());
    m.extend_from_slice(&t.to_le_bytes());
    m.extend_from_slice(dados);
    m.into()
}

struct Pedido {
    h264: bool,
    w: usize,
    h: usize,
    fps: u32,
}

/// Uma thread por conexão. I420 usa `watch`: leitor lento perde quadros velhos em vez de acumular atraso.
/// H.264 não pode perder unidade: vai por fila.
fn produzir(p: Pedido, bruto: watch::Sender<Bytes>, fila: tokio::sync::mpsc::Sender<Bytes>, vivo: Arc<AtomicBool>) {
    let mut enc = codificador(p.fps as f32, if p.h > 540 { 1_800_000 } else { 700_000 });
    let mut dec = openh264::decoder::Decoder::new().unwrap();
    let (mut a, mut b) = dois_lados(p.fps);
    let inicio = Instant::now();
    for n in 0u32.. {
        if !vivo.load(Ordering::Relaxed) {
            return;
        }
        let alvo = inicio + Duration::from_secs_f64(f64::from(n) / f64::from(p.fps));
        std::thread::sleep(alvo.saturating_duration_since(Instant::now()));
        let q = Quadro::sintetico(p.w, p.h, n);
        let t = agora_ms();
        let au = enc.encode(&q).unwrap().to_vec();
        for x in a.protect_video(&au).iter().filter_map(|x| b.unprotect_video(x)).flatten() {
            if p.h264 {
                let chave = whatsapp_rust::wacore::voip::h264::au_has_idr(&x);
                if fila.blocking_send(mensagem(n, chave, t, &x)).is_err() {
                    return;
                }
            } else if let Ok(Some(img)) = dec.decode(&x) {
                bruto.send_replace(mensagem(n, false, t, &Quadro::de(&img).dados));
            }
        }
    }
}

type Resultados = broadcast::Sender<String>;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (porta, pasta) = (args[1].parse::<u16>()?, PathBuf::from(&args[2]));
    let ler = move |nome: &'static str| {
        let f = pasta.join(nome);
        move || async move { Html(std::fs::read_to_string(f).unwrap_or_default()) }
    };
    let app = Router::new()
        .route("/", get(ler("index.html")))
        .route("/sondagem", get(ler("sondagem.html")))
        .route("/ws", get(|ws: WebSocketUpgrade, Query(q): Query<std::collections::HashMap<String, String>>| async move {
            let num = |k: &str, d: usize| q.get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
            let p = Pedido { h264: q.get("formato").is_some_and(|f| f == "h264"), w: num("w", 640), h: num("h", 480), fps: num("fps", 30) as u32 };
            ws.on_upgrade(move |mut s| async move {
                let (tx, mut rx) = watch::channel(Bytes::new());
                let (ftx, mut frx) = tokio::sync::mpsc::channel(8);
                let vivo = Arc::new(AtomicBool::new(true));
                let v = vivo.clone();
                std::thread::spawn(move || produzir(p, tx, ftx, v));
                loop {
                    let m = tokio::select! {
                        Some(m) = frx.recv() => m,
                        Ok(()) = rx.changed() => rx.borrow_and_update().clone(),
                        else => break,
                    };
                    if s.send(Message::Binary(m)).await.is_err() {
                        break;
                    }
                }
                vivo.store(false, Ordering::Relaxed);
            })
        }))
        // Eventos pequenos em paralelo, como o SSE do app: medem se o vídeo os atrasa.
        .route("/sse", get(|| async {
            let ritmo = tokio_stream::wrappers::IntervalStream::new(tokio::time::interval(Duration::from_millis(100)));
            Sse::new(tokio_stream::StreamExt::map(ritmo, |_| Ok::<_, Infallible>(Event::default().data(agora_ms().to_string()))))
        }))
        .route("/resultado", post(|State(tx): State<Resultados>, corpo: String| async move {
            println!("{corpo}");
            let _ = tx.send(corpo);
        }))
        // O medidor pede isto antes de abrir a página e recebe o resultado seguinte.
        .route("/proximo", get(|State(tx): State<Resultados>| async move { tx.subscribe().recv().await.unwrap_or_default().into_response() }))
        .with_state(broadcast::channel(8).0);
    let l = tokio::net::TcpListener::bind(("127.0.0.1", porta)).await?;
    eprintln!("http://127.0.0.1:{porta}");
    axum::serve(l, app).await?;
    Ok(())
}
