//! Câmera do aparelho nas Configurações: `GET /api/calls/cameras` lista (sem ligar nenhuma) e
//! `GET /api/calls/camera?id=` é o WebSocket da prévia, no formato do vídeo recebido (`video.rs`).
//! A câmera só fica ligada enquanto a conexão existe e a página pede quadros. Antes de fechar por conta
//! própria, o servidor manda um texto com o motivo (menos à página que parou de pedir). Nada é gravado nem
//! sai deste PC.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use inbox_core::call_camera::{CallCamera, CameraDevice};
use inbox_core::call_video::Frame;
use serde_json::json;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot, watch};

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

const NONE: &str = "Nenhuma câmera encontrada.";
const FAILED: &str = if cfg!(windows) {
    "Não foi possível abrir a câmera. Veja se outro programa a usa e confira Configurações do Windows → Privacidade → Câmera."
} else {
    "Não foi possível abrir a câmera. Veja se outro programa a está usando."
};
const LOST: &str = "A câmera parou de responder.";
const EXPIRED: &str = "A prévia parou depois de 2 minutos.";

/// A câmera e a vez de usá-la: uma prévia por vez.
pub struct Preview {
    camera: Arc<dyn CallCamera>,
    limit: Duration,
    idle: Duration,
    turn: Arc<Semaphore>,
    /// A última lista, para responder enquanto a câmera está em uso.
    listed: Mutex<Vec<CameraDevice>>,
}

impl Preview {
    pub fn new(camera: Arc<dyn CallCamera>, limit: Duration, idle: Duration) -> Arc<Self> {
        Arc::new(Self { camera, limit, idle, turn: Arc::new(Semaphore::new(1)), listed: Mutex::default() })
    }

    async fn turn(&self) -> Option<OwnedSemaphorePermit> {
        tokio::time::timeout(HANDOVER, self.turn.clone().acquire_owned()).await.ok()?.ok()
    }
}

impl std::fmt::Debug for Preview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Preview")
    }
}

/// Bloqueio e chamada (a chamada vai usar a câmera: o teste não disputa com ela).
fn unavailable(app: &Shared) -> Option<HttpError> {
    if app.lock.locked() {
        return Some(HttpError::new(423, "O app está bloqueado."));
    }
    app.wa.current_call().is_some().then(|| HttpError::new(409, "Há uma chamada em andamento."))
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
    if let Some(turn) = preview.turn().await {
        let (done, listed) = oneshot::channel();
        let shared = preview.clone();
        // A vez vai junto: pedido cancelado não a solta antes de a enumeração acabar.
        std::thread::spawn(move || {
            let devices = shared.camera.devices();
            *shared.listed.lock().unwrap() = devices;
            drop(turn);
            let _ = done.send(());
        });
        let _ = listed.await;
    }
    let cameras = preview.listed.lock().unwrap().clone();
    json(&json!({ "cameras": cameras }))
}

pub async fn open(State(app): State<Shared>, headers: HeaderMap, Query(query): Query<HashMap<String, String>>, ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>) -> Response {
    if let Some(e) = refusal(&app, &headers) {
        return e.into_response();
    }
    let Some(preview) = app.camera.clone() else { return HttpError::new(404, "Rota não encontrada.").into_response() };
    if let Some(e) = unavailable(&app) {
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
    if let Some(e) = unavailable(&app) {
        return e.into_response();
    }
    let id = query.get("id").cloned();
    ws.on_upgrade(move |socket| show(app, socket, preview, id, turn))
}

async fn show(app: Shared, mut socket: WebSocket, preview: Arc<Preview>, id: Option<String>, turn: OwnedSemaphorePermit) {
    let (tx, frames) = watch::channel(None);
    let (opened, ready) = oneshot::channel();
    let camera = preview.camera.clone();
    std::thread::spawn(move || capture(&*camera, id.as_deref(), turn, opened, tx));
    let why = match ready.await.unwrap_or(Err(FAILED)) {
        Err(why) => Some(why),
        Ok(()) => {
            let watching = frames.clone();
            match tokio::time::timeout(preview.limit, stream(&app, &mut socket, frames, Some(preview.idle))).await {
                Err(_) => Some(EXPIRED),
                // Só a câmera solta o lado que envia.
                Ok(()) => watching.has_changed().is_err().then_some(LOST),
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
fn capture(camera: &dyn CallCamera, id: Option<&str>, _turn: OwnedSemaphorePermit, opened: oneshot::Sender<Result<(), &'static str>>, frames: watch::Sender<Option<Arc<Frame>>>) {
    let devices = camera.devices();
    // A escolhida que sumiu dá lugar à primeira.
    let Some(device) = devices.iter().find(|d| Some(d.id.as_str()) == id).or(devices.first()) else {
        let _ = opened.send(Err(NONE));
        return;
    };
    let mut stream = match camera.open(&device.id) {
        Ok(stream) => stream,
        Err(e) => {
            eprintln!("[câmera] não abriu: {e:#}");
            let _ = opened.send(Err(FAILED));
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
