//! Câmera do aparelho nas Configurações: `GET /api/calls/cameras` lista (sem ligar nenhuma) e
//! `GET /api/calls/camera?id=` é o WebSocket da prévia, no formato do vídeo recebido (`video.rs`).
//! A câmera só fica ligada enquanto a conexão existe e a página pede quadros. Antes de fechar por conta
//! própria, o servidor manda um texto com o motivo (menos à página que parou de pedir). Nada é gravado nem
//! sai deste PC.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use inbox_core::call_camera::{CAMERA_FAILED, CAMERA_LOST, CallCamera, SharedCamera};
use inbox_core::call_video::Frame;
use serde_json::json;
use tokio::sync::{OwnedSemaphorePermit, oneshot, watch};

use crate::app::Shared;
use crate::http::{ApiResult, HttpError, json, own_origin};
use crate::video::{refusal, send, stream};

/// Prévia esquecida aberta não deixa a câmera ligada.
pub const PREVIEW_LIMIT: Duration = Duration::from_secs(120);
/// Página que não pede quadro há isto (encoberta, travada, bloqueio por tempo parado) perde a prévia.
pub const PREVIEW_IDLE: Duration = Duration::from_secs(5);
/// Quem acabou de parar a prévia ainda está soltando a câmera: a seguinte espera isto antes de ser recusada.
/// Abrir a câmera no Windows pode levar mais de 2 s. Curto nos testes, para não esperarem.
const HANDOVER: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(5) };

const EXPIRED: &str = "A prévia parou depois de 2 minutos.";
const TAKEN: &str = "A chamada vai usar a câmera.";

/// Uma prévia por vez, na câmera que a chamada também usa.
pub struct Preview {
    camera: Arc<SharedCamera>,
    limit: Duration,
    idle: Duration,
}

impl Preview {
    pub fn new(camera: Arc<dyn CallCamera>, limit: Duration, idle: Duration) -> Arc<Self> {
        Arc::new(Self { camera: SharedCamera::new(camera), limit, idle })
    }

    async fn turn(&self) -> Option<OwnedSemaphorePermit> {
        self.camera.turn(HANDOVER).await
    }

    /// A câmera, para a chamada disputar a mesma vez.
    pub fn shared(&self) -> Arc<SharedCamera> {
        self.camera.clone()
    }
}

impl std::fmt::Debug for Preview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Preview")
    }
}

/// Bloqueio e chamada, inclusive a de outra conta que usa a câmera: o teste não disputa com ela.
fn unavailable(app: &Shared, preview: &Preview) -> Option<HttpError> {
    if app.lock.locked() {
        return Some(HttpError::new(423, "O app está bloqueado."));
    }
    (preview.camera.claimed() || app.wa.current_call().is_some()).then(|| HttpError::new(409, "Há uma chamada em andamento."))
}

pub async fn list(app: &Shared, headers: &HeaderMap) -> ApiResult {
    let Some(preview) = app.camera.clone() else { return Err(HttpError::new(404, "Rota não encontrada.")) };
    // Os nomes das câmeras são só para a página do app. Processo local não manda nenhum dos dois cabeçalhos.
    let foreign_site = headers.get("sec-fetch-site").is_some_and(|site| site != "same-origin");
    let foreign_origin = headers.get(header::ORIGIN).is_some_and(|o| !o.to_str().is_ok_and(|o| own_origin(o, app.port)));
    if foreign_site || foreign_origin {
        return Err(HttpError::new(403, "Origem não permitida."));
    }
    // Na vez da câmera: no Windows, soltar uma derruba o Media Foundation no meio de uma enumeração.
    // A chamada só a devolve no fim: enquanto a usa vale a última lista, que a abertura dela já leu.
    let mut last = preview.camera.listed();
    let turn = tokio::select! {
        biased;
        _ = last.wait_for(|devices| !devices.is_empty()), if preview.camera.claimed() => None,
        turn = preview.turn() => turn,
    };
    if let Some(turn) = turn {
        let (done, listed) = oneshot::channel();
        let shared = preview.clone();
        // A vez vai junto: pedido cancelado não a solta antes de a enumeração acabar.
        std::thread::spawn(move || {
            shared.camera.list();
            drop(turn);
            let _ = done.send(());
        });
        let _ = listed.await;
    }
    let cameras = last.borrow().clone();
    json(&json!({ "cameras": cameras }))
}

pub async fn open(State(app): State<Shared>, headers: HeaderMap, Query(query): Query<HashMap<String, String>>, ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>) -> Response {
    if let Some(e) = refusal(&app, &headers) {
        return e.into_response();
    }
    let Some(preview) = app.camera.clone() else { return HttpError::new(404, "Rota não encontrada.").into_response() };
    if let Some(e) = unavailable(&app, &preview) {
        return e.into_response();
    }
    let ws = match ws {
        Ok(ws) => ws,
        Err(e) => return e.into_response(),
    };
    let Some(turn) = preview.turn().await else {
        return HttpError::new(409, "Já há uma prévia aberta.").into_response();
    };
    // A espera dá tempo de o app ser bloqueado ou de uma chamada chegar.
    if let Some(e) = unavailable(&app, &preview) {
        return e.into_response();
    }
    let id = query.get("id").cloned();
    ws.on_upgrade(move |socket| show(app, socket, preview, id, turn))
}

async fn show(app: Shared, mut socket: WebSocket, preview: Arc<Preview>, id: Option<String>, turn: OwnedSemaphorePermit) {
    let (tx, frames) = watch::channel(None);
    let (opened, ready) = oneshot::channel();
    let camera = preview.camera.clone();
    let mut claims = camera.claims();
    std::thread::spawn(move || capture(&camera, id.as_deref(), turn, opened, tx));
    let why = match ready.await.unwrap_or(Err(CAMERA_FAILED)) {
        Err(why) => Some(why),
        Ok(()) => {
            let watching = frames.clone();
            tokio::select! {
                // A chamada passa na frente.
                _ = claims.wait_for(|calls| *calls > 0) => Some(TAKEN),
                shown = tokio::time::timeout(preview.limit, stream(&app, &mut socket, frames, Some(preview.idle))) => match shown {
                    Err(_) => Some(EXPIRED),
                    // Só a câmera solta o lado que envia.
                    Ok(()) => watching.has_changed().is_err().then_some(CAMERA_LOST),
                },
            }
        }
    };
    if let Some(why) = why {
        send(&mut socket, Message::Text(why.into())).await;
    }
    send(&mut socket, Message::Close(None)).await;
}

/// Liga a câmera e publica as imagens até ninguém mais olhar. Roda numa thread só dela.
/// `_turn` é parâmetro para ser solto depois da câmera, que é variável local.
fn capture(camera: &SharedCamera, id: Option<&str>, _turn: OwnedSemaphorePermit, opened: oneshot::Sender<Result<(), &'static str>>, frames: watch::Sender<Option<Arc<Frame>>>) {
    let mut stream = match camera.open(id) {
        Ok(stream) => stream,
        Err(why) => {
            let _ = opened.send(Err(why));
            return;
        }
    };
    let _ = opened.send(Ok(()));
    let mut seq = 0;
    while !frames.is_closed() {
        match stream.read() {
            Ok(Some(mut frame)) => {
                seq += 1;
                frame.seq = seq;
                frames.send_replace(Some(Arc::new(frame)));
            }
            Ok(None) => {}
            Err(e) => {
                eprintln!("[câmera] parou: {e:#}");
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests;
