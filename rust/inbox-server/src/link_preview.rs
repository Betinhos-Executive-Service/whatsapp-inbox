//! Prévia de link (Open Graph), como o cartão que o WhatsApp mostra abaixo da mensagem
//! (porta de `server/link-preview.ts`). Tudo BLOQUEANTE: o chamador usa `spawn_blocking`.
//!
//! - `fetch_preview(url)`: JSON `{url, title, description, image, site}` ou `None` (falha também vira `None`,
//!   como no TS; o `Err` existe só para a assinatura e hoje nunca é devolvido). Cache de 6 h, 300 entradas.
//! - `first_url(text)` e `fetch_thumbnail(url)`: prévia ao enviar (o limite de 3,5 s no total fica com o chamador).
//!
//! Diferenças em relação ao TS: pedidos idênticos e simultâneos não são unificados (cada um busca); o DNS é
//! resolvido para checar os IPs e o cliente HTTP resolve de novo ao conectar; entidade numérica de
//! substituto isolado (`&#55357;`) vira U+FFFD, pois uma `String` Rust não guarda substituto solto.

use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use regex::{Captures, Regex};
use serde_json::{Value, json};
use url::{Host, Url};

const MAX_HTML: usize = 512 * 1024;
const TIMEOUT: Duration = Duration::from_millis(6000);
const TTL: Duration = Duration::from_secs(6 * 60 * 60);
const CACHE_MAX: usize = 300;
const SEND_WAIT: Duration = Duration::from_millis(3500);
const MAX_THUMB: usize = 100 * 1024;
const USER_AGENT: &str = "Mozilla/5.0 (compatible; WhatsAppInbox/1.0; +link-preview)";

// ---- cache (6 h, 300 entradas; sai o mais antigo inserido, como o Map do JS) ----

#[derive(Default)]
struct Cache {
    map: HashMap<String, (Instant, Option<Value>)>,
    order: VecDeque<String>,
}

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Cache::default()))
}

/// Prévia em cache por 6 h; falha vira `None` (a mensagem fica só com o link).
pub(crate) fn fetch_preview(raw: &str) -> anyhow::Result<Option<Value>> {
    if let Ok(c) = cache().lock()
        && let Some((at, value)) = c.map.get(raw)
        && at.elapsed() < TTL
    {
        return Ok(value.clone());
    }
    let value = load(raw).ok().flatten();
    if let Ok(mut c) = cache().lock() {
        if c.map.insert(raw.to_string(), (Instant::now(), value.clone())).is_none() {
            c.order.push_back(raw.to_string());
        }
        if c.map.len() > CACHE_MAX
            && let Some(old) = c.order.pop_front()
        {
            c.map.remove(&old);
        }
    }
    Ok(value)
}

// ---- segurança (SSRF) ----

/// Endereços da rede local ou do próprio computador não são buscados.
pub(crate) fn is_private_address(ip: &str) -> bool {
    match ip.parse::<IpAddr>() {
        Ok(IpAddr::V6(v6)) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_private_v4(v4.octets());
            }
            // Mesmas regras do TS, sobre o texto do endereço.
            let v = v6.to_string();
            v == "::1" || v == "::" || v.starts_with("fc") || v.starts_with("fd") || v.starts_with("fe80")
        }
        Ok(IpAddr::V4(v4)) => is_private_v4(v4.octets()),
        Err(_) => false,
    }
}

fn is_private_v4([a, b, ..]: [u8; 4]) -> bool {
    a == 10 || a == 127 || a == 0 || (a == 169 && b == 254) || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168) || (a == 100 && (64..=127).contains(&b))
}

/// Valida o link (só http/https, nada local) e devolve a URL já normalizada.
fn safe_url(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw).map_err(|e| e.to_string())?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err("Só links http e https.".into());
    }
    let ips: Vec<String> = match url.host() {
        Some(Host::Ipv4(ip)) => vec![ip.to_string()],
        Some(Host::Ipv6(ip)) => vec![ip.to_string()],
        Some(Host::Domain(host)) => {
            if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
                return Err("Endereço local.".into());
            }
            (host, 80).to_socket_addrs().map_err(|e| e.to_string())?.map(|a| a.ip().to_string()).collect()
        }
        None => return Err("Endereço local.".into()),
    };
    if ips.is_empty() || ips.iter().any(|ip| is_private_address(ip)) {
        return Err("Endereço local.".into());
    }
    Ok(url)
}

// ---- parse do HTML ----

/// Espaço em branco do `\s` do JS (inclui U+FEFF e não inclui U+0085), para usar dentro de classes.
const WS: &str = r"\t\n\x0B\x0C\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}";

static RE_DEC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&#(\d+);").unwrap());
static RE_HEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)&#x([0-9a-f]+);").unwrap());
static RE_NAMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)&([a-z]+);").unwrap());
static RE_WS: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("[{WS}]+")).unwrap());
static RE_META: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<meta(?-u:\b)[^>]*>").unwrap());
static RE_TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<title[^>]*>([^<]*)</title>").unwrap());
static RE_ATTR: LazyLock<HashMap<&'static str, Regex>> = LazyLock::new(|| {
    ["property", "name", "content"]
        .into_iter()
        .map(|n| (n, Regex::new(&format!(r#"(?i)(?-u:\b){n}[{WS}]*=[{WS}]*(?:"([^"]*)"|'([^']*)'|([^{WS}>]+))"#)).unwrap()))
        .collect()
});
static RE_JPEG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)image/jpe?g").unwrap());
static RE_END_HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</head>").unwrap());

fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}

/// Primeiros `n` code units UTF-16 (o `slice(0, n)` do JS), sem partir um caractere ao meio.
fn slice_utf16(s: &str, n: usize) -> &str {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        units += c.len_utf16();
        if units > n {
            return &s[..i];
        }
    }
    s
}

/// `String.fromCodePoint`: `None` (RangeError no JS) acima de U+10FFFF; substituto solto vira U+FFFD.
fn code_point(n: Option<u32>) -> Option<char> {
    match n {
        Some(n) if n <= 0x10FFFF => Some(char::from_u32(n).unwrap_or('\u{fffd}')),
        _ => None,
    }
}

fn entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        _ => return None,
    })
}

/// Decodifica entidades e normaliza espaços, passo a passo como o TS. `None` = `fromCodePoint` falharia.
fn decode(text: &str) -> Option<String> {
    let mut bad = false;
    let mut step = |re: &Regex, input: &str, radix: u32| -> String {
        re.replace_all(input, |c: &Captures| match code_point(u32::from_str_radix(&c[1], radix).ok()) {
            Some(ch) => ch.to_string(),
            None => {
                bad = true;
                String::new()
            }
        })
        .into_owned()
    };
    let a = step(&RE_DEC, text, 10);
    let b = step(&RE_HEX, &a, 16);
    if bad {
        return None;
    }
    let c = RE_NAMED.replace_all(&b, |c: &Captures| entity(&c[1].to_lowercase()).map_or_else(|| c[0].to_string(), str::to_string));
    Some(js_trim(&RE_WS.replace_all(&c, " ")).to_string())
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<Captures<'a>> {
    RE_ATTR[name].captures(tag)
}

fn first_group<'a>(c: &Captures<'a>) -> &'a str {
    (1..=3).find_map(|i| c.get(i)).map_or("", |m| m.as_str())
}

/// Lê og:/twitter: e `<title>` do HTML. `None` = sem título (ou entidade inválida, que no TS derruba a prévia).
pub(crate) fn parse_preview(html: &str, base: &Url) -> Option<Value> {
    let head = slice_utf16(html, MAX_HTML);
    let mut meta: HashMap<String, String> = HashMap::new();
    for m in RE_META.find_iter(head) {
        let tag = m.as_str();
        let Some(key) = attr(tag, "property").or_else(|| attr(tag, "name")) else { continue };
        let Some(content) = attr(tag, "content") else { continue };
        let k = first_group(&key).to_lowercase();
        if let std::collections::hash_map::Entry::Vacant(slot) = meta.entry(k) {
            slot.insert(decode(first_group(&content))?);
        }
    }
    let get = |k: &str| meta.get(k).filter(|v| !v.is_empty()).cloned();
    let title_tag = RE_TITLE.captures(head).map(|c| c[1].to_string()).filter(|t| !t.is_empty());
    let title = match get("og:title").or_else(|| get("twitter:title")) {
        Some(t) => t,
        None => match title_tag {
            Some(t) => decode(&t)?,
            None => String::new(),
        },
    };
    if title.is_empty() {
        return None;
    }
    let description = get("og:description").or_else(|| get("twitter:description")).or_else(|| get("description"));
    let image = get("og:image")
        .or_else(|| get("og:image:url"))
        .or_else(|| get("twitter:image"))
        .and_then(|raw| base.join(&raw).ok())
        .filter(|u| u.scheme() == "https" || u.scheme() == "http")
        .map(|u| u.to_string());
    let site = get("og:site_name").unwrap_or_else(|| base.host_str().unwrap_or("").strip_prefix("www.").unwrap_or(base.host_str().unwrap_or("")).to_string());
    Some(json!({
        "url": base.as_str(),
        "title": slice_utf16(&title, 300),
        "description": description.as_deref().map(|d| slice_utf16(d, 500)),
        "image": image,
        "site": site,
    }))
}

// ---- rede ----

enum Hop {
    /// Redirecionamento para este destino.
    Next(Url),
    /// Resposta final.
    Done(ureq::http::Response<ureq::Body>),
}

/// Um pedido GET sem seguir redirecionamento; o destino do redirecionamento é revalidado por `safe_url`.
fn get_once(url: &Url, accept: &str, remaining: Duration) -> Result<Hop, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().max_redirects(0).max_redirects_will_error(false).http_status_as_error(false).build().into();
    let mut req = agent.get(url.as_str()).header("accept", accept);
    if accept.starts_with("text/html") {
        req = req.header("user-agent", USER_AGENT).header("accept-language", "pt-BR,pt;q=0.9,en;q=0.8");
    }
    let res = req.config().timeout_global(Some(remaining)).build().call().map_err(|e| e.to_string())?;
    let status = res.status().as_u16();
    if (300..400).contains(&status) {
        if let Some(next) = res.headers().get("location").and_then(|v| v.to_str().ok()) {
            let dest = url.join(next).map_err(|e| e.to_string())?;
            return Ok(Hop::Next(safe_url(dest.as_str())?));
        }
    }
    Ok(Hop::Done(res))
}

fn header(res: &ureq::http::Response<ureq::Body>, name: &str) -> String {
    res.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
}

fn load(raw: &str) -> Result<Option<Value>, String> {
    let mut url = safe_url(raw)?;
    let deadline = Instant::now() + TIMEOUT;
    // Redirecionamentos um a um, conferindo cada destino.
    for _ in 0..5 {
        let remaining = deadline.checked_duration_since(Instant::now()).ok_or("Tempo esgotado.")?;
        let mut res = match get_once(&url, "text/html,application/xhtml+xml", remaining)? {
            Hop::Next(next) => {
                url = next;
                continue;
            }
            Hop::Done(res) => res,
        };
        if !res.status().is_success() || !header(&res, "content-type").contains("html") {
            return Ok(None);
        }
        let mut reader = res.body_mut().as_reader();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        while buf.len() < MAX_HTML {
            let n = reader.read(&mut chunk).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            // O <head> já chegou: não precisa do resto.
            let latin1: String = chunk[..n].iter().map(|&b| char::from(b)).collect();
            if RE_END_HEAD.is_match(&latin1) {
                break;
            }
        }
        return Ok(parse_preview(&String::from_utf8_lossy(&buf), &url));
    }
    Ok(None)
}

// ---- prévia ao enviar ----

/// Primeiro link do texto: como foi escrito e a URL completa (sem pontuação final).
pub(crate) fn first_url(text: &str) -> Option<(String, String)> {
    static RE_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r#"(?i)(?-u:\b)(?:https?://|www\.)[^{WS}<>"'`]+"#)).unwrap());
    static RE_TAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.,;:!?)\]}]+$").unwrap());
    let m = RE_URL.find(text)?;
    let matched = RE_TAIL.replace(m.as_str(), "").into_owned();
    let lower = matched.to_ascii_lowercase();
    let url = if lower.starts_with("http://") || lower.starts_with("https://") { matched.clone() } else { format!("https://{matched}") };
    Some((matched, url))
}

/// Miniatura JPEG pequena da prévia (até 100 KB, espera até 3,5 s); outra coisa fica sem miniatura.
pub(crate) fn fetch_thumbnail(raw: &str) -> Option<Vec<u8>> {
    let mut url = safe_url(raw).ok()?;
    let deadline = Instant::now() + SEND_WAIT;
    for _ in 0..4 {
        let remaining = deadline.checked_duration_since(Instant::now())?;
        let mut res = match get_once(&url, "image/jpeg,image/*", remaining).ok()? {
            Hop::Next(next) => {
                url = next;
                continue;
            }
            Hop::Done(res) => res,
        };
        let size: usize = header(&res, "content-length").parse().unwrap_or(0);
        let is_jpeg = RE_JPEG.is_match(&header(&res, "content-type"));
        if !res.status().is_success() || !is_jpeg || size > MAX_THUMB {
            return None;
        }
        let mut body = Vec::new();
        res.body_mut().as_reader().take(MAX_THUMB as u64 + 1).read_to_end(&mut body).ok()?;
        return (body.len() <= MAX_THUMB).then_some(body);
    }
    None
}

/// Prévia completa do primeiro link do texto (bloqueante; o chamador limita a espera a `SEND_WAIT`).
pub(crate) fn send_preview(text: &str) -> Option<inbox_core::wa::LinkPreview> {
    let (matched, url) = first_url(text)?;
    let p = fetch_preview(&url).ok()??;
    let s = |k: &str| p.get(k).and_then(Value::as_str).map(String::from);
    let jpeg_thumbnail = s("image").and_then(|img| fetch_thumbnail(&img));
    Some(inbox_core::wa::LinkPreview { canonical_url: s("url")?, matched_text: matched, title: s("title")?, description: s("description").filter(|d| !d.is_empty()), jpeg_thumbnail })
}

/// `send_preview` com no máximo 3,5 s de espera; falha ou demora envia sem prévia.
pub(crate) async fn send_preview_async(text: &str) -> Option<inbox_core::wa::LinkPreview> {
    if first_url(text).is_none() {
        return None;
    }
    let text = text.to_owned();
    tokio::time::timeout(SEND_WAIT, tokio::task::spawn_blocking(move || send_preview(&text))).await.ok()?.ok()?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://www.exemplo.com.br/a/b").unwrap()
    }

    #[test]
    fn enderecos_privados() {
        for ip in ["10.0.0.1", "127.0.0.1", "0.0.0.0", "169.254.1.1", "172.16.0.1", "172.31.255.1", "192.168.1.1", "100.64.0.1", "::1", "::", "fd00::1", "fe80::1", "::ffff:192.168.0.1"] {
            assert!(is_private_address(ip), "{ip}");
        }
        for ip in ["8.8.8.8", "172.32.0.1", "100.128.0.1", "2001:4860:4860::8888", "::ffff:8.8.8.8", "nao-e-ip"] {
            assert!(!is_private_address(ip), "{ip}");
        }
    }

    #[test]
    fn urls_bloqueadas_sem_rede() {
        for u in ["ftp://x.com", "http://localhost/x", "http://api.localhost/", "http://impressora.local/", "http://127.0.0.1:8080/", "http://[::1]/", "http://192.168.0.10/", "http://2130706433/"] {
            assert!(safe_url(u).is_err(), "{u}");
        }
        assert!(safe_url("http://8.8.8.8/").is_ok());
    }

    #[test]
    fn parse_og_com_entidades() {
        let html = r#"<html><head><meta property="og:title" content="Caf&eacute; &amp; P&#227;o &#x1F600;"><meta property='og:description' content='Linha  um
dois &quot;x&quot;'>
<META NAME="og:image" CONTENT=/img/capa.jpg><meta property="og:site_name" content="Padaria"><title>Outro</title></head></html>"#;
        let v = parse_preview(html, &base()).unwrap();
        assert_eq!(
            v,
            json!({"url": "https://www.exemplo.com.br/a/b", "title": "Caf&eacute; & Pão 😀", "description": "Linha um dois \"x\"", "image": "https://www.exemplo.com.br/img/capa.jpg", "site": "Padaria"})
        );
        // Ordem das chaves igual à do TS.
        assert_eq!(serde_json::to_string(&v).unwrap().find("\"url\"").unwrap(), 1);
    }

    #[test]
    fn parse_titulo_e_site_padrao() {
        let v = parse_preview("<title> Olá\n mundo </title><meta name=description content=\"d\">", &base()).unwrap();
        assert_eq!(v, json!({"url": "https://www.exemplo.com.br/a/b", "title": "Olá mundo", "description": "d", "image": null, "site": "exemplo.com.br"}));
        assert!(parse_preview("<html><head></head></html>", &base()).is_none());
        // Entidade fora do Unicode derruba a prévia, como o RangeError do TS.
        assert!(parse_preview("<meta property=og:title content=\"a &#1114112; b\">", &base()).is_none());
        // Imagem com esquema que não é http(s) é descartada; título é cortado em 300.
        let v = parse_preview(&format!("<meta property=\"og:title\" content=\"{}\"><meta property=\"og:image\" content=\"data:image/png;base64,AA\">", "x".repeat(400)), &base()).unwrap();
        assert_eq!(v["title"].as_str().unwrap().len(), 300);
        assert_eq!(v["image"], Value::Null);
    }

    #[test]
    fn primeiro_link() {
        assert_eq!(first_url("veja www.exemplo.com/x?a=1, ok"), Some(("www.exemplo.com/x?a=1".into(), "https://www.exemplo.com/x?a=1".into())));
        assert_eq!(first_url("(https://a.com/b). fim"), Some(("https://a.com/b".into(), "https://a.com/b".into())));
        assert_eq!(first_url("sem link"), None);
    }
}
