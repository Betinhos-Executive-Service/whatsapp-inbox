//! API local e arquivos da interface, porte de `server/http.ts`.

use std::collections::HashMap;
use std::convert::Infallible;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::{Path as UrlPath, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde::Serialize;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::app::Shared;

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
                if !allowed.iter().any(|h| origin == format!("http://{h}")) {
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

fn token_matches(given: &[u8], token: &[u8]) -> bool {
    if given.len() != token.len() || token.is_empty() {
        return false;
    }
    given.iter().zip(token).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

type Q = Query<HashMap<String, String>>;

fn slice200(s: Option<&String>) -> String {
    s.map(|s| s.chars().take(200).collect()).unwrap_or_default()
}

async fn state(State(app): State<Shared>) -> ApiResult {
    json(&app.public_state())
}

async fn chats(State(app): State<Shared>) -> ApiResult {
    let store = app.store.clone();
    raw_json(tokio::task::spawn_blocking(move || store.list_chats_json(5000)).await??)
}

async fn search(State(app): State<Shared>, Query(q): Q) -> ApiResult {
    let store = app.store.clone();
    let query = slice200(q.get("q"));
    raw_json(tokio::task::spawn_blocking(move || store.cached_json(format!("search\u{1}{query}"), |s| s.search(&query, 50))).await??)
}

async fn starred(State(app): State<Shared>) -> ApiResult {
    let store = app.store.clone();
    json(&tokio::task::spawn_blocking(move || store.list_starred(300)).await??)
}

async fn contacts(State(app): State<Shared>) -> ApiResult {
    let store = app.store.clone();
    json(&tokio::task::spawn_blocking(move || store.list_contacts()).await??)
}

async fn labels(State(app): State<Shared>) -> ApiResult {
    json(&app.store.list_labels()?)
}

async fn quick_replies(State(app): State<Shared>) -> ApiResult {
    json(&app.store.list_quick_replies()?)
}

/// `/api/chats/:jid` e `/api/chats/:jid/:ação` (GET).
async fn chat_get(State(app): State<Shared>, UrlPath(rest): UrlPath<String>, Query(q): Q) -> ApiResult {
    let (jid_enc, action) = match rest.split_once('/') {
        Some((j, a)) => (j.to_string(), format!("/{a}")),
        None => (rest.clone(), String::new()),
    };
    let jid = jid_enc;
    let store = app.store.clone();
    if !store.has_chat(&jid)? {
        return Err(HttpError::new(404, "Conversa não encontrada."));
    }
    match action.as_str() {
        "/messages" => {
            if let Some(around) = q.get("around").filter(|a| !a.is_empty()).cloned() {
                let list = tokio::task::spawn_blocking(move || store.list_messages_around(&jid, &around, 20, 1000)).await??;
                return match list {
                    Some(l) => json(&l),
                    None => Err(HttpError::new(404, "Mensagem não encontrada.")),
                };
            }
            let before = q.get("before").and_then(|b| b.parse::<f64>().ok()).filter(|b| *b != 0.0 && !b.is_nan()).map(|b| b as i64);
            let limit = q.get("limit").and_then(|l| l.parse::<f64>().ok()).filter(|l| *l != 0.0 && !l.is_nan()).unwrap_or(80.0).clamp(1.0, 500.0) as i64;
            let key = format!("msgs\u{1}{jid}\u{1}{before:?}\u{1}{limit}");
            raw_json(tokio::task::spawn_blocking(move || store.cached_json(key, |s| s.list_messages(&jid, before, limit))).await??)
        }
        "/search" => {
            let query = slice200(q.get("q"));
            json(&tokio::task::spawn_blocking(move || store.search_in_chat(&jid, &query, 500)).await??)
        }
        _ => Err(HttpError::new(404, "Rota não encontrada.")),
    }
}

async fn events(State(app): State<Shared>) -> Response {
    let first = format!("event: state\ndata: {}\n\n", serde_json::to_string(&app.public_state()).unwrap_or_default());
    let rx = BroadcastStream::new(app.events.subscribe());
    let stream = tokio_stream::once(Ok::<Bytes, Infallible>(Bytes::from(first)))
        .chain(rx.filter_map(|m| m.ok().map(|s| Ok::<Bytes, Infallible>(Bytes::from(s.as_bytes().to_vec())))));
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

async fn fallback(State(app): State<Shared>, method: Method, headers: HeaderMap, req: Request) -> ApiResult {
    let path = req.uri().path().to_string();
    if path.starts_with("/api/") {
        return Err(HttpError::new(404, "Rota não encontrada."));
    }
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

pub fn router(app: Shared) -> Router {
    Router::new()
        .route("/api/events", get(events))
        .route("/api/state", get(state))
        .route("/api/chats", get(chats))
        .route("/api/search", get(search))
        .route("/api/starred", get(starred))
        .route("/api/contacts", get(contacts))
        .route("/api/labels", get(labels))
        .route("/api/quick-replies", get(quick_replies))
        .route("/api/chats/{*rest}", get(chat_get))
        .fallback(fallback)
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}
