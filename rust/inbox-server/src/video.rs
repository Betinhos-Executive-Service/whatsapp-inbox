//! `GET /api/calls/video`, o vídeo recebido na chamada, e `GET /api/calls/own-video`, a própria câmera como sai
//! para o outro lado: por WebSocket, para a página desta conta.
//!
//! A página pede e o servidor responde, um quadro por pedido: ela manda um texto com a largura máxima que
//! vai mostrar, em pixels (`0` = tamanho original), e recebe um binário com a imagem mais nova que ainda não
//! viu, assim que houver uma. O WebSocket do navegador não tem freio: sem o pedido, uma página lenta
//! acumularia imagens velhas.
//!
//! Binário: 16 bytes (4 `u32` little-endian: largura, altura, quartos de volta no sentido horário para ficar
//! em pé, número da imagem) e o I420 sem folga (Y, U, V).

use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use inbox_core::call_video::{Frame, Frames};
use tokio::time::Instant;

use crate::app::Shared;
use crate::http::{HttpError, own_origin};

/// Página que parou de ler não segura a conexão: sem o prazo, o fim da chamada e o bloqueio esperariam por ela.
const SEND_LIMIT: Duration = Duration::from_secs(5);

/// O pedido saiu da página do app. Processo local não manda `Origin`.
pub(crate) fn from_page(app: &Shared, headers: &HeaderMap) -> bool {
    headers.get(header::ORIGIN).and_then(|o| o.to_str().ok()).is_some_and(|o| own_origin(o, app.port))
}

/// As travas de quem mostra imagem na tela: vídeo da chamada e prévia da câmera.
pub(crate) fn refusal(app: &Shared, headers: &HeaderMap) -> Option<HttpError> {
    // Imagem é só para a tela: o MCP não tem estas rotas.
    if headers.contains_key("x-inbox-token") {
        return Some(HttpError::new(404, "Rota não encontrada."));
    }
    // WebSocket abre por GET, que o `guard` não confere: sem isto um site aberto neste PC leria o vídeo.
    if !from_page(app, headers) {
        return Some(HttpError::new(403, "Origem não permitida."));
    }
    app.lock.locked().then(|| HttpError::new(423, "O app está bloqueado."))
}

pub async fn open(State(app): State<Shared>, headers: HeaderMap, ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>) -> Response {
    let frames = app.wa.call_video();
    show(app, &headers, ws, frames, "Não há vídeo para mostrar.")
}

pub async fn open_own(State(app): State<Shared>, headers: HeaderMap, ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>) -> Response {
    let frames = app.wa.own_video();
    show(app, &headers, ws, frames, "A sua câmera está desligada.")
}

fn show(app: Shared, headers: &HeaderMap, ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>, frames: Option<Frames>, none: &str) -> Response {
    if let Some(e) = refusal(&app, headers) {
        return e.into_response();
    }
    let Some(frames) = frames.filter(|_| app.store.video_calls() && !app.call_video_hidden()) else {
        return HttpError::new(409, none).into_response();
    };
    match ws {
        Ok(ws) => ws.on_upgrade(move |mut socket| async move {
            stream(&app, &mut socket, frames, None).await;
            send(&mut socket, Message::Close(None)).await;
        }),
        Err(e) => e.into_response(),
    }
}

/// Até as imagens acabarem (fim da chamada, câmera que para), o app ser bloqueado, a página sair ou, na chamada, a
/// pasta de trancadas fechar sendo ela de uma delas. `idle` é só da prévia de Configurações, que não mostra a
/// chamada: ela acaba quando a página passa esse tempo sem pedir quadro. Quem chama fecha o WebSocket.
pub(crate) async fn stream(app: &Shared, socket: &mut WebSocket, mut frames: Frames, idle: Option<Duration>) {
    let mut lock = app.lock.changes();
    let mut end = frames.clone();
    let ended = async move {
        let _ = end.wait_for(|_| false).await;
    };
    tokio::pin!(ended);
    let mut asked: Option<usize> = None;
    // Desde quando a página deve um pedido.
    let mut since = Instant::now();
    while !app.lock.locked() {
        tokio::select! {
            () = &mut ended => break,
            _ = lock.changed() => {}
            () = tokio::time::sleep_until(since + idle.unwrap_or_default()), if idle.is_some() && asked.is_none() => break,
            message = socket.recv() => match message {
                Some(Ok(Message::Text(width))) => match width.parse() {
                    Ok(width) => asked = Some(width),
                    Err(_) => break,
                },
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => break,
            },
            Ok(()) = frames.changed(), if asked.is_some() => {
                let frame = frames.borrow_and_update().clone();
                if let (Some(frame), Some(width)) = (frame, asked.take()) {
                    // Reduzir 720p custa alguns ms: fora das threads do tokio.
                    let Ok(bytes) = tokio::task::spawn_blocking(move || encode(&frame, width)).await else { break };
                    if app.lock.locked() || (idle.is_none() && app.call_video_hidden()) || !send(socket, Message::Binary(bytes.into())).await {
                        break;
                    }
                    since = Instant::now();
                }
            }
        }
    }
}

pub(crate) async fn send(socket: &mut WebSocket, message: Message) -> bool {
    matches!(tokio::time::timeout(SEND_LIMIT, socket.send(message)).await, Ok(Ok(())))
}

/// `max_width` vale para a imagem já em pé; nunca aumenta.
fn encode(f: &Frame, max_width: usize) -> Vec<u8> {
    let shown = if f.rotation % 2 == 0 { f.width } else { f.height };
    let (w, h) = if max_width == 0 || max_width >= shown {
        (f.width, f.height)
    } else {
        let fit = |side: usize| (side * max_width / shown).max(2) & !1;
        (fit(f.width), fit(f.height))
    };
    let mut out = Vec::with_capacity(16 + w * h * 3 / 2);
    for n in [w as u32, h as u32, u32::from(f.rotation), f.seq] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    out.extend_from_slice(&f.shrunk(w, h));
    out
}

#[cfg(test)]
mod tests;
