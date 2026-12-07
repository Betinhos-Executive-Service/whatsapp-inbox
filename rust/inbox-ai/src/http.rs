//! Envio HTTP com as mesmas regras de repetição dos SDKs do TypeScript (TypeSafe e Anthropic).

use std::time::Duration;

use rand::Rng;
use reqwest::{Client, RequestBuilder, header::HeaderMap};

/// Cliente HTTP compartilhado: rustls, um só pool de conexões.
pub fn new_client() -> Client {
    Client::builder().user_agent("betinhos-whatsapp-inbox/ai").build().expect("cliente HTTP")
}

#[derive(Clone, Copy, Debug)]
pub struct Retry {
    pub max_retries: u32,
    /// Espera inicial; dobra a cada tentativa até `max_ms`, com até 25% de desconto aleatório.
    pub initial_ms: f64,
    pub max_ms: f64,
    /// O SDK da Anthropic também repete 409 e respeita `x-should-retry`.
    pub anthropic_rules: bool,
    /// Maior `Retry-After` aceito (ms).
    pub retry_after_cap_ms: f64,
}

impl Retry {
    /// `TypeSafeClient`: 408, 429 e 5xx; espera de 0,5 s a 5 s.
    pub const fn typesafe(max_retries: u32) -> Self {
        Self { max_retries, initial_ms: 500.0, max_ms: 5000.0, anthropic_rules: false, retry_after_cap_ms: 60_000.0 }
    }
    /// SDK da Anthropic: 408, 409, 429 e 5xx; espera de 0,5 s a 8 s.
    pub const fn anthropic(max_retries: u32) -> Self {
        Self { max_retries, initial_ms: 500.0, max_ms: 8000.0, anthropic_rules: true, retry_after_cap_ms: 2_147_483_647.0 }
    }
    /// Sem espera entre tentativas (testes).
    pub const fn without_delay(mut self) -> Self {
        self.initial_ms = 0.0;
        self.max_ms = 0.0;
        self
    }

    fn retries_status(&self, status: u16, headers: &HeaderMap) -> bool {
        if self.anthropic_rules {
            match headers.get("x-should-retry").and_then(|v| v.to_str().ok()) {
                Some("true") => return true,
                Some("false") => return false,
                _ => {}
            }
            return matches!(status, 408 | 409 | 429) || status >= 500;
        }
        matches!(status, 408 | 429) || (500..600).contains(&status)
    }

    fn delay(&self, attempt: u32, headers: Option<&HeaderMap>) -> Duration {
        if let Some(h) = headers {
            let header_ms = h.get("retry-after-ms").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<f64>().ok()).or_else(|| {
                h.get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<f64>().ok()).map(|s| s * 1000.0)
            });
            if let Some(ms) = header_ms
                && ms >= 0.0
                && ms <= self.retry_after_cap_ms
                && (ms > 0.0 || !self.anthropic_rules)
            {
                return Duration::from_millis(ms as u64);
            }
        }
        let exp = (self.initial_ms * 2f64.powi(attempt as i32)).min(self.max_ms);
        let jitter = 1.0 - rand::rng().random::<f64>() * 0.25;
        Duration::from_millis((exp * jitter).round() as u64)
    }
}

/// Resposta final (2xx ou erro HTTP que não vale repetir).
pub struct Reply {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: String,
}

impl Reply {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Falha de transporte depois de esgotar as repetições.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transport {
    Timeout,
    Connection,
}

/// Envia o pedido (refeito por `build` a cada tentativa), repetindo como o SDK. `timeout` vale por tentativa.
pub async fn send(build: impl Fn() -> RequestBuilder, timeout: Duration, retry: Retry) -> Result<Reply, Transport> {
    let mut attempt = 0u32;
    loop {
        let result = async {
            let res = build().timeout(timeout).send().await?;
            let status = res.status().as_u16();
            let headers = res.headers().clone();
            let body = res.text().await?;
            Ok::<_, reqwest::Error>(Reply { status, headers, body })
        }
        .await;
        match result {
            Ok(reply) => {
                if reply.ok() || attempt >= retry.max_retries || !retry.retries_status(reply.status, &reply.headers) {
                    return Ok(reply);
                }
                tokio::time::sleep(retry.delay(attempt, Some(&reply.headers))).await;
            }
            Err(e) => {
                if attempt >= retry.max_retries {
                    return Err(if e.is_timeout() { Transport::Timeout } else { Transport::Connection });
                }
                tokio::time::sleep(retry.delay(attempt, None)).await;
            }
        }
        attempt += 1;
    }
}

/// Mensagem do `APIError` do SDK da TypeSafe: `<status> <detalhe>`.
pub fn typesafe_error(status: u16, body: &str) -> String {
    let parsed: Option<serde_json::Value> = if body.is_empty() { None } else { serde_json::from_str(body).ok() };
    let detail = match &parsed {
        None => (!body.is_empty()).then(|| body.to_string()),
        Some(serde_json::Value::String(s)) => (!s.is_empty()).then(|| s.clone()),
        Some(serde_json::Value::Object(o)) => {
            let from_error = match o.get("error") {
                Some(serde_json::Value::String(s)) => Some(s.clone()),
                Some(serde_json::Value::Object(e)) => e.get("message").and_then(|m| m.as_str()).map(String::from),
                _ => None,
            };
            from_error
                .or_else(|| o.get("message").and_then(|m| m.as_str()).map(String::from))
                .or_else(|| o.get("detail").and_then(|m| m.as_str()).map(String::from))
                .or_else(|| o.get("detail").and_then(|d| d.as_object()).and_then(|d| d.get("message")).and_then(|m| m.as_str()).map(String::from))
                .or_else(|| o.get("detail").and_then(|d| d.as_array()).and_then(|d| validation_errors(d)))
        }
        _ => None,
    };
    if let Some(d) = detail {
        return format!("{status} {d}");
    }
    if body.is_empty() {
        return format!("{status} status code (no body)");
    }
    let raw = match &parsed {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
        None => body.to_string(),
    };
    let units: Vec<u16> = raw.encode_utf16().collect();
    if units.len() > 200 { format!("{status} {}…", crate::js::slice(&raw, 200)) } else { format!("{status} {raw}") }
}

fn validation_errors(items: &[serde_json::Value]) -> Option<String> {
    let parts: Vec<String> = items
        .iter()
        .filter_map(|e| {
            let msg = e.get("msg")?.as_str()?;
            let loc = e
                .get("loc")
                .and_then(|l| l.as_array())
                .map(|l| l.iter().filter(|x| x.as_str() != Some("body")).map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).collect::<Vec<_>>().join("."))
                .unwrap_or_default();
            Some(if loc.is_empty() { msg.to_string() } else { format!("{loc}: {msg}") })
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// Mensagem do `APIError` do SDK da Anthropic (`<status> <mensagem ou JSON do corpo>`).
pub fn anthropic_error(status: u16, body: &str) -> String {
    let parsed: Option<serde_json::Value> = serde_json::from_str(body).ok().filter(|v: &serde_json::Value| !v.is_null() && v.as_bool() != Some(false));
    let msg = match &parsed {
        Some(v) => match v.get("message") {
            Some(serde_json::Value::String(s)) if !s.is_empty() => Some(s.clone()),
            Some(m) if !m.is_null() && m.as_str() != Some("") => Some(m.to_string()),
            _ => Some(v.to_string()),
        },
        None => (!body.is_empty()).then(|| body.to_string()),
    };
    match msg {
        Some(m) if !m.is_empty() => format!("{status} {m}"),
        _ => format!("{status} status code (no body)"),
    }
}
