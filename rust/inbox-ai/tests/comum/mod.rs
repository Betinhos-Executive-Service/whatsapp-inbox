//! Utilidades dos testes de paridade: servidor HTTP falso, fixtures geradas pelo TS e comparação de JSON.
#![allow(dead_code)]

use std::sync::{Arc, Mutex};

pub mod entrada;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::response::Response;
use inbox_core::types::{Label, Message};
use serde_json::{Value, json};

pub const HEADERS: [&str; 5] = ["authorization", "x-api-key", "anthropic-version", "anthropic-beta", "content-type"];

pub fn expected() -> Value {
    serde_json::from_str(include_str!("../fixtures/ai-expected.json")).expect("ai-expected.json")
}

pub fn cases() -> Value {
    serde_json::from_str(include_str!("../fixtures/ai-cases.json")).expect("ai-cases.json")
}

/// Uma resposta enfileirada no servidor falso.
#[derive(Clone)]
pub struct Reply {
    pub status: u16,
    pub body: String,
    pub headers: Vec<(String, String)>,
}

/// Lê `{status, body, headers?}` do fixture.
pub fn reply_from(v: &Value) -> Reply {
    let body = match &v["body"] {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let headers = v["headers"].as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect()).unwrap_or_default();
    Reply { status: v["status"].as_u64().unwrap_or(200) as u16, body, headers }
}

pub struct Fake {
    pub base: String,
    pub seen: Arc<Mutex<Vec<Value>>>,
}

impl Fake {
    /// Pedidos recebidos no formato do fixture (`method`, `url`, `headers`, `body`).
    pub fn requests(&self) -> Vec<Value> {
        self.seen.lock().unwrap().clone()
    }
}

struct St {
    queue: Mutex<Vec<Reply>>,
    seen: Arc<Mutex<Vec<Value>>>,
    raw_multipart: bool,
}

async fn handle(State(st): State<Arc<St>>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let bytes = to_bytes(body, usize::MAX).await.unwrap_or_default();
    let mut headers = serde_json::Map::new();
    for h in HEADERS {
        if let Some(v) = parts.headers.get(h) {
            headers.insert(h.into(), json!(v.to_str().unwrap_or("")));
        }
    }
    let ctype = parts.headers.get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let parsed = if st.raw_multipart && ctype.starts_with("multipart/form-data") {
        multipart(&ctype, &bytes)
    } else if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)))
    };
    if st.raw_multipart {
        // O multipart leva boundary aleatório: o cabeçalho de tipo é comparado só pelo prefixo.
        headers.insert("content-type".into(), json!("multipart/form-data"));
    }
    st.seen.lock().unwrap().push(json!({
        "method": parts.method.as_str(),
        "url": parts.uri.path_and_query().map(|p| p.as_str()).unwrap_or(""),
        "headers": headers,
        "body": parsed,
    }));
    let reply = {
        let mut q = st.queue.lock().unwrap();
        if q.is_empty() { Reply { status: 500, body: "{\"error\":\"fila vazia\"}".into(), headers: vec![] } } else { q.remove(0) }
    };
    let mut res = Response::builder().status(reply.status).header("content-type", "application/json");
    for (k, v) in &reply.headers {
        res = res.header(k, v);
    }
    res.body(Body::from(reply.body)).unwrap()
}

/// Lê um multipart/form-data: campos de texto viram string; arquivos, `{filename, type, size}`.
fn multipart(ctype: &str, body: &[u8]) -> Value {
    let boundary = ctype.split("boundary=").nth(1).unwrap_or("").trim_matches('"').to_string();
    let delim = format!("--{boundary}");
    let text = String::from_utf8_lossy(body).to_string();
    let mut out = serde_json::Map::new();
    for part in text.split(&delim).skip(1) {
        let part = part.strip_prefix("\r\n").unwrap_or(part);
        if part.starts_with("--") || part.trim().is_empty() {
            continue;
        }
        let Some((head, rest)) = part.split_once("\r\n\r\n") else { continue };
        let content = rest.strip_suffix("\r\n").unwrap_or(rest);
        let name = head.split("name=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("").to_string();
        let filename = head.split("filename=\"").nth(1).and_then(|s| s.split('"').next());
        let value = match filename {
            Some(f) => {
                let ty = head.lines().find(|l| l.to_ascii_lowercase().starts_with("content-type:")).map(|l| l[13..].trim().to_string()).unwrap_or_default();
                json!({ "filename": f, "type": ty, "size": content.len() })
            }
            None => json!(content),
        };
        out.insert(name, value);
    }
    Value::Object(out)
}

/// Sobe um servidor em porta efêmera que responde a fila e guarda os pedidos.
pub async fn fake(replies: Vec<Reply>) -> Fake {
    start(replies, false).await
}

pub async fn fake_multipart(replies: Vec<Reply>) -> Fake {
    start(replies, true).await
}

async fn start(replies: Vec<Reply>, raw_multipart: bool) -> Fake {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let st = Arc::new(St { queue: Mutex::new(replies), seen: seen.clone(), raw_multipart });
    let app = Router::new().fallback(handle).with_state(st);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });
    Fake { base: format!("http://127.0.0.1:{port}"), seen }
}

pub fn message(v: &Value) -> Message {
    Message {
        chat_jid: v["chatJid"].as_str().unwrap().into(),
        id: v["id"].as_str().unwrap().into(),
        from_me: v["fromMe"].as_bool().unwrap(),
        at: v["at"].as_i64().unwrap(),
        text: v["text"].as_str().unwrap().into(),
        kind: v["kind"].as_str().unwrap().into(),
        media: if v["media"].is_null() { None } else { Some(v["media"].clone()) },
        quoted: None,
        deleted: false,
        sender: None,
        ack: None,
        edited_at: None,
        reactions: vec![],
        contacts: None,
        extra: None,
        poll: None,
        starred: false,
        forwarded: 0,
        original: None,
    }
}

pub fn messages(v: &Value) -> Vec<Message> {
    v.as_array().unwrap().iter().map(message).collect()
}

pub fn labels(v: &Value) -> Vec<Label> {
    v.as_array().unwrap().iter().map(|l| Label { name: l["name"].as_str().unwrap().into(), description: l["description"].as_str().unwrap().into(), wa_id: None }).collect()
}

pub fn examples(v: &Value) -> Vec<inbox_core::inputs::LabelExample> {
    v.as_array().unwrap().iter().map(|e| inbox_core::inputs::LabelExample { label: e["label"].as_str().unwrap().into(), snippet: e["snippet"].as_str().unwrap().into() }).collect()
}

/// Troca o campo `agora` do estado (muda a cada execução) por um valor fixo.
pub fn normaliza(v: &Value) -> Value {
    match v {
        Value::String(s) => {
            let re = regex::Regex::new(r#"\\?"agora\\?":\s*\\?"[^"\\]*"#).unwrap();
            json!(re.replace_all(s, "\"agora\":\"X").to_string())
        }
        Value::Array(a) => Value::Array(a.iter().map(normaliza).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), normaliza(v))).collect()),
        other => other.clone(),
    }
}

/// Igualdade de JSON com números comparados como f64 (1 == 1.0).
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w))),
        _ => a == b,
    }
}

/// Primeira diferença, em texto curto, para a mensagem de falha.
pub fn diff(a: &Value, b: &Value, at: &str) -> Option<String> {
    if same(a, b) {
        return None;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys()) {
                if let Some(d) = diff(x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), &format!("{at}.{k}")) {
                    return Some(d);
                }
            }
            None
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => x.iter().zip(y).enumerate().find_map(|(i, (a, b))| diff(a, b, &format!("{at}[{i}]"))),
        _ => Some(format!("{at}:\n  esperado (TS):  {}\n  obtido (Rust): {}", short(a), short(b))),
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 600 { format!("{}...", s.chars().take(600).collect::<String>()) } else { s }
}

/// Compara os pedidos recebidos (já normalizados) com os do TS.
pub fn confere_pedidos(nome: &str, esperado: &Value, obtido: &[Value]) -> Option<String> {
    let esp = esperado.as_array().unwrap();
    if esp.len() != obtido.len() {
        return Some(format!("{nome}: {} pedidos esperados, {} obtidos", esp.len(), obtido.len()));
    }
    for (i, (e, o)) in esp.iter().zip(obtido).enumerate() {
        if let Some(d) = diff(&normaliza(e), &normaliza(o), &format!("{nome} pedido {i}")) {
            return Some(d);
        }
    }
    None
}

/// Resultado do TS (`result` ou `error`) contra o do Rust.
pub fn confere_resultado(nome: &str, esperado: &Value, obtido: Result<Value, String>) -> Option<String> {
    match (esperado.get("error"), obtido) {
        (Some(e), Err(o)) => diff(e, &json!(o), &format!("{nome} erro")),
        (Some(e), Ok(o)) => Some(format!("{nome}: o TS falhou ({e}) e o Rust devolveu {}", short(&o))),
        (None, Err(o)) => Some(format!("{nome}: o TS respondeu e o Rust falhou: {o}")),
        (None, Ok(o)) => diff(&esperado["result"], &o, &format!("{nome} resultado")),
    }
}

pub fn usage_json(u: inbox_ai::pricing::TokenUsage) -> Value {
    json!({ "inputTokens": u.input_tokens, "outputTokens": u.output_tokens, "cachedTokens": u.cached_tokens })
}

pub fn classificacao_json(c: &inbox_ai::jev::Classification) -> Value {
    json!({ "label": c.label, "confidence": c.confidence, "needsReply": c.needs_reply, "urgent": c.urgent, "priority": c.priority.as_str(), "reason": c.reason })
}
