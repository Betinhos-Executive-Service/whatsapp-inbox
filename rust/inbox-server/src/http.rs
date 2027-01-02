//! API local e arquivos da interface, porte de `server/http.ts`.

use std::collections::HashMap;
use std::convert::Infallible;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde::Serialize;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::app::Shared;
use crate::evento::Evento;
use crate::routes::{self, Ctx};

#[derive(Debug)]
pub struct HttpError {
    pub status: StatusCode,
    pub message: String,
}

impl HttpError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status: StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), message: message.into() }
    }
}

impl<E: Into<anyhow::Error>> From<E> for HttpError {
    fn from(e: E) -> Self {
        let e: anyhow::Error = e.into();
        eprintln!("[http] erro: {e:#}");
        Self::new(500, e.to_string())
    }
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        json_status(self.status, &serde_json::json!({ "error": self.message }))
    }
}

pub type ApiResult = Result<Response, HttpError>;

/// JSON sem cache, como o `json()` do servidor antigo.
pub fn json_status(status: StatusCode, body: &impl Serialize) -> Response {
    let bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"null".to_vec());
    let mut res = Response::new(Body::from(bytes));
    *res.status_mut() = status;
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// JSON já serializado (cache do Store).
pub fn raw_json(bytes: std::sync::Arc<[u8]>) -> ApiResult {
    let mut res = Response::new(Body::from(Bytes::from_owner(bytes)));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(res)
}

pub fn json(body: &impl Serialize) -> ApiResult {
    Ok(json_status(StatusCode::OK, body))
}

/// Origem e host locais; outro processo local (MCP) se identifica por `x-inbox-token`.
async fn guard(State(app): State<Shared>, req: Request, next: Next) -> Response {
    let port = app.port;
    let allowed = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let headers = req.headers();
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    if !allowed.iter().any(|a| a == host) {
        return HttpError::new(403, "Host não permitido.").into_response();
    }
    let given = headers.get("x-inbox-token").map(|v| v.as_bytes());
    if let Some(given) = given {
        if !token_matches(given, app.token.as_bytes()) {
            return HttpError::new(403, "Token inválido.").into_response();
        }
    }
    if req.method() != Method::GET {
        let origin = headers.get(header::ORIGIN).and_then(|h| h.to_str().ok());
        if given.is_none() {
            if let Some(origin) = origin {
                if !own_origin(origin, port) {
                    return HttpError::new(403, "Origem não permitida.").into_response();
                }
            }
        }
        let ct = headers.get(header::CONTENT_TYPE).and_then(|h| h.to_str().ok()).unwrap_or("");
        if !ct.starts_with("application/json") {
            return HttpError::new(415, "Use application/json.").into_response();
        }
    }
    next.run(req).await
}

/// `Origin` de uma página servida por esta conta.
pub(crate) fn own_origin(origin: &str, port: u16) -> bool {
    [format!("http://127.0.0.1:{port}"), format!("http://localhost:{port}")].iter().any(|own| own == origin)
}

fn token_matches(given: &[u8], token: &[u8]) -> bool {
    if given.len() != token.len() || token.is_empty() {
        return false;
    }
    given.iter().zip(token).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

/// Evento compartilhado entre os clientes do SSE sem copiar o texto para cada um.
struct SseChunk(Arc<str>);

impl AsRef<[u8]> for SseChunk {
    fn as_ref(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

/// `/api/events`: primeiro o estado e o bloqueio, depois cada evento (SSE). Com `only_lock` (tela de bloqueio)
/// saem só os eventos `lock`: a página bloqueada não recebe conversa nenhuma. Com `mcp`, os de conversa trancada
/// não saem nem com a pasta aberta.
pub fn events(app: &Shared, only_lock: bool, mcp: bool) -> Response {
    // Assina antes de ler o estado: um bloqueio que caia entre os dois não se perde.
    let rx = BroadcastStream::new(app.events.subscribe());
    let state = if only_lock { String::new() } else { format!("event: state\ndata: {}\n\n", serde_json::to_string(&app.public_state()).unwrap_or_default()) };
    let lock = app.lock.clone();
    let lock_event = move || format!("event: lock\ndata: {}\n\n", serde_json::to_string(&lock.status()).unwrap_or_default());
    let first = state + &lock_event();
    let stream = tokio_stream::once(Ok::<Bytes, Infallible>(Bytes::from(first)))
        // Página lenta que perdeu eventos: um deles pode ter sido o bloqueio, então o estado dele vai de novo.
        .chain(
            rx.map(move |m| match m {
                Ok(e) => (matches!(e.evento, Evento::Bloqueio(_)), e.trancada, e.sse().clone()),
                Err(_) => (true, false, lock_event().into()),
            })
            .filter(move |(lock, trancada, _)| (!only_lock || *lock) && !(mcp && *trancada))
            .map(|(_, _, s)| Ok(Bytes::from_owner(SseChunk(s)))),
        );
    let mut res = Response::new(Body::from_stream(stream));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::CONNECTION, HeaderValue::from_static("keep-alive"));
    res
}

// ---- arquivos da interface (em memória, revalidados por ETag)

struct StaticFile {
    key: String,
    etag: String,
    body: Bytes,
}

static STATIC_CACHE: std::sync::LazyLock<Mutex<HashMap<PathBuf, Arc<StaticFile>>>> = std::sync::LazyLock::new(Default::default);

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "svg" => "image/svg+xml",
        "map" => "application/json",
        _ => "application/octet-stream",
    }
}

async fn read_static(file: &Path) -> std::io::Result<Arc<StaticFile>> {
    let meta = tokio::fs::metadata(file).await?;
    if !meta.is_file() {
        return Err(std::io::Error::other("não é arquivo"));
    }
    let mtime = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0);
    let key = format!("{}-{}", meta.len(), mtime);
    if let Some(hit) = STATIC_CACHE.lock().unwrap().get(file) {
        if hit.key == key {
            return Ok(hit.clone());
        }
    }
    let body = Bytes::from(tokio::fs::read(file).await?);
    let entry = Arc::new(StaticFile { etag: format!("\"{key}\""), key, body });
    STATIC_CACHE.lock().unwrap().insert(file.to_path_buf(), entry.clone());
    Ok(entry)
}

/// Arquivos da interface (`GET` fora de `/api`); outro método é 405.
pub async fn static_file(app: &Shared, method: &Method, headers: &HeaderMap, path: &str) -> ApiResult {
    if method != Method::GET {
        return Err(HttpError::new(405, "Método não permitido."));
    }
    let rel = if path == "/" { "index.html".to_string() } else { percent_decode(path.trim_start_matches('/')) };
    let rel_path = Path::new(&rel);
    if rel_path.components().any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_))) {
        return Err(HttpError::new(403, "Caminho inválido."));
    }
    let file = app.dist_dir.join(rel_path);
    let entry = match read_static(&file).await {
        Ok(e) => e,
        Err(_) if path == "/" => return Err(HttpError::new(503, "Interface não compilada. Rode pnpm build.")),
        Err(_) => return Err(HttpError::new(404, "Arquivo não encontrado.")),
    };
    let hashed = path.starts_with("/assets/") || path.starts_with("/chunks/");
    let mut res = Response::new(Body::empty());
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type(&file)));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(if hashed { "public, max-age=31536000, immutable" } else { "no-cache" }));
    h.insert(header::ETAG, HeaderValue::from_str(&entry.etag).unwrap());
    // Outro site não embute o app para induzir cliques (no botão Bloquear, por exemplo).
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("SAMEORIGIN"));
    if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(entry.etag.as_str()) {
        *res.status_mut() = StatusCode::NOT_MODIFIED;
        return Ok(res);
    }
    *res.body_mut() = Body::from(entry.body.clone());
    Ok(res)
}

pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("zz"), 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

async fn dispatch(State(app): State<Shared>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let query = parts.uri.query().map(|q| url::form_urlencoded::parse(q.as_bytes()).map(|(k, v)| (k.into_owned(), v.into_owned())).collect()).unwrap_or_default();
    let mut ctx = Ctx { app, method: parts.method, path: parts.uri.path().to_string(), query, headers: parts.headers, body: std::sync::Mutex::new(body) };
    match routes::handle(&mut ctx).await {
        Ok(res) => res,
        Err(e) => e.into_response(),
    }
}

pub fn router(app: Shared) -> Router {
    Router::new()
        .route("/api/calls/video", axum::routing::get(crate::video::open).fallback(dispatch))
        .route("/api/calls/own-video", axum::routing::get(crate::video::open_own).fallback(dispatch))
        .route("/api/calls/camera", axum::routing::get(crate::camera::open).fallback(dispatch))
        .fallback(dispatch)
        .layer(middleware::from_fn_with_state(app.clone(), guard)).with_state(app)
}
