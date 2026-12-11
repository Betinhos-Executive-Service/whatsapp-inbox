//! Servidor MCP (stdio) do WhatsApp Inbox para o Claude Code, porte de `server/mcp.ts`, `server/inbox-client.ts` e
//! `server/mcp-main.ts`, ampliado só aqui: lê (com transcrição dos áudios), organiza, propõe rascunhos e, com dupla
//! validação, envia e executa ações que o contato vê ou que não têm volta. Essas ferramentas só preparam a ação e
//! devolvem uma prévia com um código; `confirmar_acao` executa depois que o usuário disse "sim" a essa prévia.
//! O protocolo é JSON-RPC em linhas, por stdin/stdout: stdout é só do protocolo (nada de `println!` solto), e os
//! erros voltam ao Claude como `isError`.
//! Processo próprio e síncrono (sem tokio): fala com o app pela API HTTP local com o token do `mcp.json`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde_json::{Map, Value, json};

use crate::mcp::{McpAccount, default_file, read_file};

pub const INBOX_UNAVAILABLE: &str = "Abra o WhatsApp Inbox neste computador e tente de novo.";
/// Mesmo limite do envio pela interface.
const MAX_MEDIA: u64 = 100 * 1024 * 1024;
const PROPOSED: &str = "Rascunho proposto; a pessoa decide enviar no WhatsApp Inbox.";
const PROTOCOLS: [&str; 4] = ["2025-06-18", "2025-03-26", "2024-11-05", "2024-10-07"];

// ---- cliente da API local

/// Arquivo baixado da API (`media`).
pub struct MediaFile {
    pub body: Vec<u8>,
    pub mimetype: String,
    pub file_name: Option<String>,
}

/// Ação preparada à espera de `confirmar_acao`: a chamada exata à API local, já montada.
struct Prepared {
    method: &'static str,
    path: String,
    body: Option<Value>,
    summary: String,
    done: String,
    at: Instant,
    /// Conta (id) e número mostrados na prévia: a confirmação só executa por eles.
    account: String,
    phone: String,
}

/// Prazo para o usuário confirmar a prévia; depois disso, prepara de novo.
const CONFIRM_TTL: Duration = Duration::from_secs(10 * 60);
/// Ações pendentes guardadas (com anexo, o corpo inteiro fica na memória).
const MAX_PENDING: usize = 10;

/// Barato de clonar: os clones (um por conta usada) dividem as ações pendentes.
#[derive(Clone)]
pub struct Client {
    file: PathBuf,
    agent: ureq::Agent,
    /// Conta escolhida (id); `None` é a principal.
    account: Option<String>,
    pending: Rc<RefCell<HashMap<String, Prepared>>>,
    /// Telefones (só dígitos) cujas mensagens de texto `enviar_mensagem` manda direto, sem prévia nem código.
    direct: Rc<HashSet<String>>,
}

/// Variável com os telefones liberados para envio direto de texto, separados por vírgula (ex.: 5512999990000).
pub const DIRECT_ENV: &str = "WHATSAPP_INBOX_ENVIO_DIRETO";

fn digits(s: &str) -> String {
    s.split('@').next().unwrap_or_default().chars().filter(char::is_ascii_digit).collect()
}

impl Client {
    pub fn new(file: PathBuf) -> Self {
        Self { file, agent: ureq::Agent::config_builder().http_status_as_error(false).build().into(), account: None, pending: Rc::default(), direct: Rc::default() }
    }
    /// Libera envio direto de texto para estes telefones (lista vinda de `DIRECT_ENV`).
    pub fn with_direct(mut self, list: &str) -> Self {
        self.direct = list.split(',').map(digits).filter(|d| d.len() >= 8).collect::<HashSet<_>>().into();
        self
    }
    /// Só conversa individual (nunca grupo) de telefone liberado, e só pela conta principal.
    fn is_direct(&self, jid: &str) -> bool {
        self.account.is_none() && jid.ends_with("@s.whatsapp.net") && self.direct.contains(&digits(jid))
    }

    fn chat_path(jid: &str) -> String {
        format!("/api/chats/{}", encode(jid))
    }

    /// As contas do app, a principal primeiro. Relê o arquivo a cada chamada: o app pode ter reiniciado com porta e token novos.
    fn accounts(&self) -> Result<Vec<McpAccount>, String> {
        Ok(read_file(&self.file).ok_or(INBOX_UNAVAILABLE)?.accounts)
    }

    /// A conta deste cliente. Conta que sumiu é erro, nunca outra no lugar.
    fn account(&self) -> Result<McpAccount, String> {
        let mut all = self.accounts()?.into_iter();
        match &self.account {
            None => all.next(),
            Some(id) => all.find(|a| a.id == *id),
        }
        .ok_or_else(|| "Esta conta não existe mais no app. Veja as contas com listar_contas.".into())
    }

    fn for_account(&self, id: &str) -> Self {
        Self { account: Some(id.into()), ..self.clone() }
    }

    /// Cliente da conta pedida pelo id ou pelo nome (sem diferenciar maiúsculas).
    fn select(&self, wanted: &str) -> Result<Self, String> {
        let all = self.accounts()?;
        let name = wanted.trim().to_lowercase();
        let found: Vec<usize> = match all.iter().position(|a| a.id == wanted.trim()) {
            Some(i) => vec![i],
            None => (0..all.len()).filter(|i| all[*i].name.to_lowercase() == name).collect(),
        };
        let list = || all.iter().map(|a| format!("{} (id {})", a.name, a.id)).collect::<Vec<_>>().join(", ");
        match found[..] {
            [0] => Ok(self.clone()),
            [i] => Ok(self.for_account(&all[i].id)),
            [] => Err(format!("Conta \"{wanted}\" não existe no app. Contas: {}.", list())),
            _ => Err(format!("Há mais de uma conta com o nome \"{wanted}\". Use o id. Contas: {}.", list())),
        }
    }

    /// Situação da conexão da conta com o WhatsApp e o número (só dígitos; vazio se ainda não há).
    fn connection(&self) -> Result<(String, String), String> {
        let state = self.request("GET", "/api/state", None)?;
        let me = s(&state["connection"], "me").unwrap_or("").split('@').next().unwrap_or("").to_string();
        Ok((s(&state["connection"], "status").unwrap_or("desconhecida").to_string(), me))
    }

    /// Conta e número por onde uma ação vai sair; desconectada é erro.
    fn sender(&self) -> Result<(McpAccount, String), String> {
        let account = self.account()?;
        let (status, phone) = self.connection()?;
        if status != "conectado" {
            return Err(format!("A conta \"{}\" não está conectada ao WhatsApp (situação: {status}). Nada foi feito.", account.name));
        }
        Ok((account, phone))
    }

    fn list_accounts(&self) -> Result<Value, String> {
        let list = self.accounts()?.into_iter().enumerate().map(|(i, a)| {
            let state = if a.port == 0 { None } else { self.for_account(&a.id).connection().ok() };
            let (status, phone) = state.unwrap_or_else(|| ("fora do ar".into(), String::new()));
            json!({ "id": a.id, "nome": a.name, "numero": phone, "conectada": status == "conectado", "situacao": status, "ativa": a.active, "principal": i == 0 })
        });
        Ok(Value::Array(list.collect()))
    }

    fn raw(&self, method: &str, path: &str, body: Option<&Value>) -> Result<ureq::http::Response<ureq::Body>, String> {
        let info = self.account()?;
        if info.port == 0 {
            return Err(format!("A conta \"{}\" não está funcionando no WhatsApp Inbox. Abra essa conta no app e tente de novo.", info.name));
        }
        let url = format!("http://127.0.0.1:{}{path}", info.port);
        let sent = match (method, body) {
            ("GET", _) => self.agent.get(&url).header("x-inbox-token", &info.token).call(),
            ("DELETE", _) => self.agent.delete(&url).header("x-inbox-token", &info.token).header("content-type", "application/json").call(),
            (m, body) => {
                let text = body.map(Value::to_string).unwrap_or_default();
                let req = match m {
                    "POST" => self.agent.post(&url),
                    "PUT" => self.agent.put(&url),
                    _ => self.agent.patch(&url),
                };
                req.header("x-inbox-token", &info.token).header("content-type", "application/json").send(text.as_str())
            }
        };
        let mut res = sent.map_err(|_| INBOX_UNAVAILABLE.to_string())?;
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            let data = res.body_mut().read_json::<Value>().ok();
            if status == 403 {
                return Err(INBOX_UNAVAILABLE.into());
            }
            let msg = data.as_ref().and_then(|d| d.get("error")).and_then(Value::as_str).filter(|m| !m.is_empty()).map(String::from);
            return Err(msg.unwrap_or_else(|| format!("Falha na comunicação com o app ({status}).")));
        }
        Ok(res)
    }

    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let mut res = self.raw(method, path, body)?;
        res.body_mut().read_json::<Value>().map_err(|e| e.to_string())
    }

    pub fn chats(&self) -> Result<Vec<Value>, String> {
        Ok(self.request("GET", "/api/chats", None)?.as_array().cloned().unwrap_or_default())
    }
    pub fn chat(&self, jid: &str) -> Result<Option<Value>, String> {
        Ok(self.chats()?.into_iter().find(|c| c.get("jid").and_then(Value::as_str) == Some(jid)))
    }
    pub fn messages(&self, jid: &str, before: Option<i64>, limit: Option<i64>) -> Result<Vec<Value>, String> {
        let mut q = Vec::new();
        if let Some(b) = before.filter(|b| *b != 0) {
            q.push(format!("before={b}"));
        }
        if let Some(l) = limit.filter(|l| *l != 0) {
            q.push(format!("limit={l}"));
        }
        let qs = if q.is_empty() { String::new() } else { format!("?{}", q.join("&")) };
        Ok(self.request("GET", &format!("{}/messages{qs}", Self::chat_path(jid)), None)?.as_array().cloned().unwrap_or_default())
    }
    pub fn message_info(&self, jid: &str, id: &str) -> Result<Value, String> {
        self.request("GET", &format!("{}/info?id={}", Self::chat_path(jid), encode(id)), None)
    }
    pub fn search(&self, text: &str) -> Result<Vec<Value>, String> {
        Ok(self.request("GET", &format!("/api/search?q={}", encode(text)), None)?.as_array().cloned().unwrap_or_default())
    }
    pub fn media(&self, jid: &str, id: &str) -> Result<MediaFile, String> {
        let mut res = self.raw("GET", &format!("/api/media/{}/{}?download", encode(jid), encode(id)), None)?;
        let header = |n: &str| res.headers().get(n).and_then(|v| v.to_str().ok()).map(String::from);
        let mimetype = header("content-type").unwrap_or_else(|| "application/octet-stream".into()).split(';').next().unwrap_or("").trim().to_string();
        let file_name = file_name_from_disposition(header("content-disposition").as_deref());
        let body = res.body_mut().with_config().limit(MAX_MEDIA + 1024).read_to_vec().map_err(|e| e.to_string())?;
        Ok(MediaFile { body, mimetype, file_name })
    }
    pub fn cached_transcript(&self, jid: &str, id: &str) -> Result<Value, String> {
        self.request("GET", &format!("/api/transcribe/{}/{}", encode(jid), encode(id)), None)
    }
    pub fn transcribe(&self, jid: &str, id: &str) -> Result<Value, String> {
        self.request("POST", &format!("/api/transcribe/{}/{}", encode(jid), encode(id)), Some(&json!({})))
    }
    pub fn labels(&self) -> Result<Value, String> {
        self.request("GET", "/api/labels", None)
    }
    pub fn profile(&self, jid: &str) -> Result<Value, String> {
        self.request("GET", &format!("/api/profile/{}", encode(jid)), None)
    }
    pub fn read(&self, jid: &str) -> Result<Value, String> {
        self.request("POST", &format!("{}/read", Self::chat_path(jid)), Some(&json!({})))
    }
    pub fn update(&self, jid: &str, patch: &Value) -> Result<Value, String> {
        self.request("PATCH", &Self::chat_path(jid), Some(patch))
    }
    pub fn open_chat(&self, phone: &str) -> Result<Value, String> {
        self.request("POST", "/api/open-chat", Some(&json!({ "phone": phone })))
    }
    pub fn set_pending_draft(&self, jid: &str, draft: &Value) -> Result<Value, String> {
        self.request("PUT", &format!("{}/pending-draft", Self::chat_path(jid)), Some(draft))
    }
    /// O app gera o PDF do voucher e o deixa como rascunho pendente, com a legenda.
    pub fn propose_voucher(&self, jid: &str, body: &Value) -> Result<Value, String> {
        self.request("POST", &format!("{}/voucher", Self::chat_path(jid)), Some(body))
    }

    /// Guarda a chamada e devolve a prévia com o código; nada vai ao app até `confirm`.
    fn prepare(&self, method: &'static str, path: String, body: Option<Value>, summary: String, done: &str) -> Result<Tool, String> {
        let (account, phone) = self.sender()?;
        let number = if phone.is_empty() { "número não identificado".into() } else { format!("+{phone}") };
        let summary = format!("Pela conta: {} ({number})\n{summary}", account.name);
        let mut pending = self.pending.borrow_mut();
        pending.retain(|_, p| p.at.elapsed() < CONFIRM_TTL);
        if pending.len() >= MAX_PENDING
            && let Some(oldest) = pending.iter().min_by_key(|(_, p)| p.at).map(|(k, _)| k.clone())
        {
            pending.remove(&oldest);
        }
        let code = new_code();
        pending.insert(code.clone(), Prepared { method, path, body, summary: summary.clone(), done: done.into(), at: Instant::now(), account: account.id, phone });
        Ok(text(format!(
            "NADA FOI FEITO AINDA. Ação preparada:\n{summary}\n\nCódigo: {code} (uso único, vale 10 minutos).\nMostre esta prévia ao usuário como está e pergunte se ele tem certeza. Só chame confirmar_acao depois de um \"sim\" explícito dele a esta prévia; o pedido original não conta. Se ele pedir mudança, chame cancelar_acao e prepare de novo."
        )))
    }

    /// Executa a ação do código (uso único: some mesmo se falhar, para não repetir um envio sem nova prévia).
    fn confirm(&self, code: &str, answer: &str) -> Result<Tool, String> {
        const AGAIN: &str = "Prepare a ação de novo e mostre a prévia ao usuário.";
        let p = self.pending.borrow_mut().remove(&code.trim().to_uppercase()).ok_or_else(|| format!("Código inválido ou já usado. {AGAIN}"))?;
        if p.at.elapsed() >= CONFIRM_TTL {
            return Err(format!("Código vencido (10 minutos). {AGAIN}"));
        }
        let client = self.for_account(&p.account);
        let (account, phone) = client.sender().map_err(|e| format!("{e} {AGAIN}"))?;
        if phone != p.phone {
            return Err(format!("A conta \"{}\" trocou de número depois da prévia. Nada foi feito. {AGAIN}", account.name));
        }
        client
            .request(p.method, &p.path, p.body.as_ref())
            .map_err(|e| format!("{e} A ação pode não ter sido feita: confira (ler_mensagens) antes de preparar de novo."))?;
        Ok(text(format!("{} Confirmado pelo usuário: \"{}\".\n{}", p.done, answer.trim(), p.summary)))
    }

    fn cancel(&self, code: &str) -> bool {
        self.pending.borrow_mut().remove(&code.trim().to_uppercase()).is_some()
    }
}

/// 6 caracteres sem os ambíguos (0/O, 1/I).
fn new_code() -> String {
    use rand::Rng;
    const ALPHA: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut r = rand::rng();
    (0..6).map(|_| ALPHA[r.random_range(0..ALPHA.len())] as char).collect()
}

/// `encodeURIComponent`.
use inbox_core::js::encode_uri_component as encode;

/// Nome vindo do content-disposition do servidor local (`filename*=UTF-8''...`).
fn file_name_from_disposition(header: Option<&str>) -> Option<String> {
    let h = header?;
    let lower = h.to_lowercase();
    if let Some(i) = lower.find("filename*=utf-8''") {
        let rest = &h[i + "filename*=utf-8''".len()..];
        let raw = rest.split(';').next().unwrap_or("");
        return percent_decode(raw);
    }
    let i = h.find("filename=\"")? + "filename=\"".len();
    let rest = &h[i..];
    Some(rest[..rest.find('"')?].to_string()).filter(|s| !s.is_empty())
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

// ---- texto das ferramentas

/// Resultado de uma ferramenta: itens de conteúdo e se é erro.
struct Tool {
    content: Vec<Value>,
    error: bool,
}

fn text(t: impl Into<String>) -> Tool {
    Tool { content: vec![json!({ "type": "text", "text": t.into() })], error: false }
}

fn fail(e: impl std::fmt::Display) -> Tool {
    Tool { content: vec![json!({ "type": "text", "text": format!("Erro: {e}") })], error: true }
}

use inbox_core::js::slice_utf16_lossy as slice16;

/// Dias desde 1970 para (ano, mês, dia) civil (algoritmo de Howard Hinnant).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `dd/MM HH:mm` em America/Sao_Paulo. Fuso fixo de -3 h: o Brasil não tem horário de verão desde 2019.
fn when(ms: i64) -> String {
    let local = ms - 3 * 3_600_000;
    let (_, m, d) = civil(local.div_euclid(86_400_000));
    let day_ms = local.rem_euclid(86_400_000);
    format!("{d:02}/{m:02} {:02}:{:02}", day_ms / 3_600_000, day_ms % 3_600_000 / 60_000)
}

/// `Date#toISOString`.
fn iso(ms: i64) -> String {
    let (y, m, d) = civil(ms.div_euclid(86_400_000));
    let day_ms = ms.rem_euclid(86_400_000);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", day_ms / 3_600_000, day_ms % 3_600_000 / 60_000, day_ms % 60_000 / 1000, day_ms % 1000)
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}
fn truthy(v: &Value, k: &str) -> bool {
    match v.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(t)) => !t.is_empty(),
        Some(Value::Null) | None => false,
        Some(_) => true,
    }
}
fn num(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

fn chat_summary(c: &Value) -> Value {
    let last_at = num(c, "lastAt");
    let draft = c.get("pendingDraft").filter(|d| !d.is_null());
    json!({
        "jid": c.get("jid"),
        "nome": c.get("name"),
        "telefone": c.get("phone"),
        "grupo": c.get("isGroup"),
        "status": c.get("status"),
        "etiqueta": c.get("label"),
        "etiquetasExtras": c.get("extraLabels"),
        "naoLidas": num(c, "unread") + if truthy(c, "markedUnread") { 1.0 } else { 0.0 },
        "ultimaMensagem": c.get("lastText"),
        "ultimaDeMim": c.get("lastFromMe"),
        "ultimaEm": if last_at != 0.0 { Value::String(iso(last_at as i64)) } else { Value::Null },
        "prioridadeIA": c.get("ai").and_then(|a| a.get("priority")).filter(|p| !p.is_null()).cloned().unwrap_or(Value::Null),
        "nota": c.get("note"),
        "rascunhoPendente": draft.map(|d| json!({ "texto": d.get("text"), "comAnexo": d.get("hasMedia") })).unwrap_or(Value::Null),
    })
}

fn media_tag(m: &Value) -> String {
    let Some(media) = m.get("media").filter(|x| x.is_object()) else { return String::new() };
    let seconds = num(media, "seconds");
    let dur = if seconds != 0.0 { format!(" {}:{:02}", (seconds / 60.0).floor() as i64, (seconds % 60.0 + 0.5).floor() as i64) } else { String::new() };
    let file = s(media, "fileName").filter(|f| !f.is_empty()).map(|f| format!(" {f}")).unwrap_or_default();
    format!(" {{{}{dur}{file}}}", s(media, "type").unwrap_or("undefined"))
}

fn format_message(m: &Value, chat: Option<&Value>) -> String {
    let group = chat.is_some_and(|c| truthy(c, "isGroup"));
    let author = if truthy(m, "fromMe") {
        "Eu".to_string()
    } else if group && truthy(m, "sender") {
        s(m, "sender").unwrap_or("").split('@').next().unwrap_or("").to_string()
    } else {
        chat.and_then(|c| s(c, "name")).unwrap_or("Contato").to_string()
    };
    let quoted = m.get("quoted").filter(|q| q.is_object()).map(|q| format!(" (respondendo: \"{}\" #{})", slice16(s(q, "text").unwrap_or(""), 60), s(q, "id").unwrap_or(""))).unwrap_or_default();
    let body = if truthy(m, "deleted") { "(apagada)".to_string() } else { s(m, "text").unwrap_or("").to_string() };
    format!("[{}] {author}: {body}{}{quoted}  #{}", when(num(m, "at") as i64), media_tag(m), s(m, "id").unwrap_or(""))
}

// ---- esquema das ferramentas

fn schema(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false, "$schema": "http://json-schema.org/draft-07/schema#" })
}

const STATUSES: [&str; 3] = ["aberta", "aguardando", "resolvida"];

fn tools() -> Vec<Value> {
    let t = |name: &str, title: &str, description: &str, input: Value| json!({ "name": name, "title": title, "description": description, "inputSchema": input });
    let voucher = json!({
        "jid": { "type": "string" },
        "legenda": { "type": "string", "maxLength": 4096, "description": "Mensagem de confirmação ao cliente, em pt-BR, com formatação do WhatsApp." },
        "servicos": {
            "type": "array", "minItems": 1, "maxItems": 20, "description": "Uma linha por OS (ida e volta ou vários dias no mesmo voucher).",
            "items": { "type": "object", "properties": {
                "os": { "type": "string", "minLength": 1, "maxLength": 40, "description": "Número da OS (cr40f_id), ex.: OS-1896." },
                "dataHoraSaida": { "type": "string", "description": "cr40f_dataehorriodesada em ISO 8601 com fuso, ex.: 2026-10-09T08:30:00-03:00." },
                "trajeto": { "type": "string", "maxLength": 500, "default": "", "description": "cr40f_trajeto." },
            }, "required": ["os", "dataHoraSaida"], "additionalProperties": false },
        },
        "passageiros": { "type": "array", "maxItems": 20, "default": [], "items": { "type": "string", "minLength": 1, "maxLength": 200 }, "description": "Nomes de cr40f_servicosporpassageiro da primeira OS, na ordem de embarque." },
        "empresa": { "type": "string", "maxLength": 200, "default": "", "description": "Cliente (_cr40f_cliente_value, valor formatado)." },
        "solicitante": { "type": "string", "maxLength": 200, "default": "", "description": "_cr40f_solicitante_value, valor formatado." },
        "email": { "type": "string", "maxLength": 200, "default": "", "description": "cr40f_email." },
        "telefone": { "type": "string", "maxLength": 500, "default": "", "description": "cr40f_passageirosetelefonedecontato." },
        "observacoes": { "type": "string", "maxLength": 2000, "default": "", "description": "cr40f_obsdeoperao (sai impresso para o cliente)." },
        "categoriaVeiculo": { "type": "string", "maxLength": 200, "default": "", "description": "cr40f_tipodeveiculo, valor formatado." },
    });
    vec![
        t("listar_contas", "Listar contas", "Contas de WhatsApp do app: id, nome, número, se está conectada, qual é a ativa (aberta na janela) e qual é a principal. As outras ferramentas usam a principal; para usar outra, passe `conta`. Conversas, mensagens e lembretes são de cada conta: repita a mesma `conta` em todas as chamadas sobre eles.", schema(json!({}), &[])),
        t("listar_conversas", "Listar conversas", "Lista conversas do WhatsApp Inbox, da mais recente para a mais antiga. Filtra por status (aberta, aguardando, resolvida), etiqueta ou só não lidas.", schema(json!({
            "status": { "type": "string", "enum": STATUSES, "description": "Só conversas neste status." },
            "etiqueta": { "type": "string", "description": "Só conversas com esta etiqueta (principal ou extra)." },
            "soNaoLidas": { "type": "boolean", "description": "Só conversas com mensagem não lida." },
            "limite": { "type": "integer", "minimum": 1, "maximum": 200, "default": 30 },
        }), &["limite"])),
        t("ler_mensagens", "Ler mensagens", "Mensagens de uma conversa em ordem cronológica. Cada linha termina com #id, usado para citar, reagir, editar, apagar ou abrir mídia em ler_midia. Resposta a outra mensagem traz \"(respondendo: \"...\" #id)\" com o id da citada. Áudio já transcrito vem com a transcrição na linha de baixo; com transcrever=true, os áudios sem transcrição são transcritos agora pelo Groq (com custo).", schema(json!({
            "jid": { "type": "string", "description": "JID da conversa (de listar_conversas)." },
            "antes": { "type": "integer", "exclusiveMinimum": 0, "description": "Só mensagens anteriores a este instante (ms desde 1970), para paginar." },
            "limite": { "type": "integer", "minimum": 1, "maximum": 500, "default": 80 },
            "transcrever": { "type": "boolean", "default": false, "description": "Transcreve agora os áudios desta página que ainda não têm transcrição (Groq, com custo)." },
        }), &["jid", "limite", "transcrever"])),
        t("buscar_mensagens", "Buscar mensagens", "Busca um texto em todas as conversas. O trecho encontrado vem entre **.", schema(json!({ "texto": { "type": "string", "minLength": 1, "maxLength": 200 } }), &["texto"])),
        t("ler_midia", "Ler mídia", "Abre a mídia de uma mensagem: áudio vira transcrição (usa a transcrição salva; sem ela, transcreve agora pelo Groq, com custo), imagem vem como imagem, os demais são salvos em uma pasta temporária e devolvem o caminho.", schema(json!({
            "jid": { "type": "string" },
            "id": { "type": "string", "description": "id da mensagem (o #id de ler_mensagens)." },
        }), &["jid", "id"])),
        t("listar_etiquetas", "Listar etiquetas", "Etiquetas disponíveis para classificar conversas, com descrição.", schema(json!({}), &[])),
        t("perfil_contato", "Perfil do contato", "Dados da conversa (nome, telefone, nota interna, status) e o perfil no WhatsApp (recado, participantes de grupo).", schema(json!({ "jid": { "type": "string" } }), &["jid"])),
        t("marcar_lida", "Marcar como lida", "Marca a conversa como lida (também manda o recibo de leitura ao WhatsApp).", schema(json!({ "jid": { "type": "string" } }), &["jid"])),
        t("atualizar_conversa", "Atualizar conversa", "Organiza a conversa (só para quem usa o Inbox; o contato não vê): status, etiqueta principal e extras (precisam existir em listar_etiquetas; null remove a principal), nota interna, fixar no topo, arquivar, silenciar ou adiar até um horário (ISO 8601; null desfaz) e marcar como não lida (naoLida=false marca como lida e manda o recibo de leitura, que o contato vê).", schema(json!({
            "jid": { "type": "string" },
            "status": { "type": "string", "enum": STATUSES },
            "etiqueta": { "anyOf": [{ "type": "string" }, { "type": "null" }] },
            "etiquetasExtras": { "type": "array", "maxItems": 20, "items": { "type": "string", "minLength": 1, "maxLength": 30 }, "description": "Lista completa das etiquetas extras (substitui a atual)." },
            "nota": { "anyOf": [{ "type": "string", "maxLength": 5000 }, { "type": "null" }] },
            "fixada": { "type": "boolean" },
            "arquivada": { "type": "boolean" },
            "silenciarAte": { "anyOf": [{ "type": "string", "minLength": 10 }, { "type": "null" }], "description": "ISO 8601, ex.: 2026-12-08T09:00:00-03:00; null tira o silêncio." },
            "adiarAte": { "anyOf": [{ "type": "string", "minLength": 10 }, { "type": "null" }], "description": "Some da lista até este horário (ISO 8601, no futuro); null desfaz." },
            "naoLida": { "type": "boolean", "description": "true marca como não lida; false marca como lida." },
        }), &["jid"])),
        t("abrir_conversa", "Abrir conversa", "Abre (ou acha) a conversa de um telefone com DDI, ex.: 5511999990000. Devolve o jid para as outras ferramentas.", schema(json!({ "telefone": { "type": "string", "minLength": 8, "maxLength": 40 } }), &["telefone"])),
        t("propor_resposta", "Propor resposta", "Cria um rascunho de resposta na conversa. NÃO envia: a pessoa vê o rascunho no WhatsApp Inbox e decide enviar, editar ou descartar. Um rascunho novo substitui o anterior.", schema(json!({
            "jid": { "type": "string" },
            "texto": { "type": "string", "minLength": 1, "maxLength": 65536, "description": "Texto pronto para o cliente, em pt-BR." },
            "citarId": { "type": "string", "description": "id da mensagem a responder (citação), opcional." },
        }), &["jid", "texto"])),
        t("propor_midia", "Propor mídia", "Cria um rascunho com um arquivo local (imagem, PDF, documento) e legenda opcional. NÃO envia: a pessoa confirma no WhatsApp Inbox. Limite de 100 MB.", schema(json!({
            "jid": { "type": "string" },
            "caminhoArquivo": { "type": "string", "minLength": 1, "description": "Caminho completo do arquivo neste computador." },
            "legenda": { "type": "string", "maxLength": 4096 },
        }), &["jid", "caminhoArquivo"])),
        t("propor_voucher", "Propor voucher de confirmação", "Gera o PDF do voucher de confirmação (mesmo modelo da Tela Voucher do Dynamics) com os dados das OS lidos do Dataverse e cria um rascunho na conversa com o PDF e a legenda. NÃO envia: a pessoa confirma no WhatsApp Inbox. Use só dados consultados; campo vazio fica vazio.", schema(voucher, &["jid", "legenda", "servicos", "passageiros", "empresa", "solicitante", "email", "telefone", "observacoes", "categoriaVeiculo"])),
        // ---- leitura e organização, sem confirmação
        t("buscar_na_conversa", "Buscar na conversa", "Busca um texto só dentro de uma conversa.", schema(json!({ "jid": { "type": "string" }, "texto": { "type": "string", "minLength": 1, "maxLength": 200 } }), &["jid", "texto"])),
        t("info_mensagem", "Informações da mensagem", "Uma mensagem com os recibos (entregue e lida por quem, quando).", schema(json!({ "jid": { "type": "string" }, "id": { "type": "string", "minLength": 1, "maxLength": 200 } }), &["jid", "id"])),
        t("carregar_historico", "Carregar histórico", "Pede ao celular as mensagens anteriores à mais antiga salva. Chegam em alguns segundos; leia de novo com ler_mensagens.", schema(json!({ "jid": { "type": "string" } }), &["jid"])),
        t("resumir_conversa", "Resumir conversa", "Resumo da conversa feito pela IA configurada no app (com custo).", schema(json!({ "jid": { "type": "string" } }), &["jid"])),
        t("favoritar_mensagem", "Favoritar mensagem", "Marca ou desmarca uma mensagem como favorita (só na sua conta; o contato não vê).", schema(json!({ "jid": { "type": "string" }, "id": { "type": "string", "minLength": 1, "maxLength": 200 }, "favorita": { "type": "boolean" } }), &["jid", "id", "favorita"])),
        t("mensagens_favoritas", "Mensagens favoritas", "Mensagens marcadas como favoritas, de todas as conversas.", schema(json!({}), &[])),
        t("listar_lembretes", "Listar lembretes", "Lembretes pendentes de uma conversa.", schema(json!({ "jid": { "type": "string" } }), &["jid"])),
        t("criar_lembrete", "Criar lembrete", "Cria um lembrete interno na conversa (o contato não vê).", schema(json!({
            "jid": { "type": "string" },
            "quando": { "type": "string", "minLength": 10, "description": "ISO 8601 com fuso, ex.: 2026-12-08T09:00:00-03:00." },
            "texto": { "type": "string", "maxLength": 300, "default": "" },
        }), &["jid", "quando", "texto"])),
        t("concluir_lembrete", "Concluir lembrete", "Marca um lembrete como feito ou o exclui.", schema(json!({ "id": { "type": "integer", "minimum": 1 }, "excluir": { "type": "boolean", "default": false } }), &["id", "excluir"])),
        t("listar_contatos", "Listar contatos", "Contatos salvos na conta do WhatsApp.", schema(json!({}), &[])),
        t("salvar_contato", "Salvar contato", "Salva ou renomeia um contato na conta do WhatsApp (o contato não é avisado).", schema(json!({
            "telefone": { "type": "string", "minLength": 8, "maxLength": 40, "description": "Com DDI, ex.: 5511999990000." },
            "nome": { "type": "string", "minLength": 1, "maxLength": 100 },
            "sobrenome": { "type": "string", "maxLength": 100 },
        }), &["telefone", "nome"])),
        t("participantes_grupo", "Participantes do grupo", "Participantes de um grupo, com quem é admin.", schema(json!({ "jid": { "type": "string" } }), &["jid"])),
        t("respostas_rapidas", "Respostas rápidas", "Respostas rápidas cadastradas no app (atalho e texto).", schema(json!({}), &[])),
        // ---- dupla validação: preparam, mostram a prévia e só executam em confirmar_acao
        t("enviar_mensagem", "Enviar mensagem (com confirmação)", &confirm_desc("Envia um texto ao contato ou grupo, de verdade, pelo WhatsApp."), schema(json!({
            "jid": { "type": "string" },
            "texto": { "type": "string", "minLength": 1, "maxLength": 65536, "description": "Texto final, em pt-BR, com a formatação do WhatsApp." },
            "citarId": { "type": "string", "minLength": 1, "maxLength": 200, "description": "id da mensagem a responder (citação), opcional." },
            "mencionar": { "type": "array", "maxItems": 256, "items": { "type": "string" }, "description": "JIDs a mencionar em grupo (o texto deve trazer @número)." },
            "mencionarTodos": { "type": "boolean", "description": "Menciona o grupo inteiro." },
        }), &["jid", "texto"])),
        t("enviar_arquivo", "Enviar arquivo (com confirmação)", &confirm_desc("Envia um arquivo local (imagem, vídeo, PDF, documento, áudio) com legenda opcional. Limite de 100 MB."), schema(json!({
            "jid": { "type": "string" },
            "caminhoArquivo": { "type": "string", "minLength": 1, "description": "Caminho completo do arquivo neste computador." },
            "legenda": { "type": "string", "maxLength": 4096 },
            "citarId": { "type": "string", "minLength": 1, "maxLength": 200 },
        }), &["jid", "caminhoArquivo"])),
        t("enviar_rascunho", "Enviar rascunho pendente (com confirmação)", &confirm_desc("Envia o rascunho pendente da conversa (o de propor_resposta, propor_midia ou propor_voucher) como está."), schema(json!({ "jid": { "type": "string" } }), &["jid"])),
        t("enviar_localizacao", "Enviar localização (com confirmação)", &confirm_desc("Envia um ponto no mapa."), schema(json!({
            "jid": { "type": "string" },
            "latitude": { "type": "number", "minimum": -90, "maximum": 90 },
            "longitude": { "type": "number", "minimum": -180, "maximum": 180 },
            "nome": { "type": "string", "maxLength": 200 },
            "endereco": { "type": "string", "maxLength": 300 },
        }), &["jid", "latitude", "longitude"])),
        t("enviar_contatos", "Enviar contatos (com confirmação)", &confirm_desc("Envia cartões de contato."), schema(json!({
            "jid": { "type": "string" },
            "contatos": { "type": "array", "minItems": 1, "maxItems": 20, "items": { "type": "object", "properties": {
                "nome": { "type": "string", "minLength": 1, "maxLength": 200 },
                "telefone": { "type": "string", "minLength": 8, "maxLength": 15, "description": "Só dígitos, com DDI." },
            }, "required": ["nome", "telefone"], "additionalProperties": false } },
        }), &["jid", "contatos"])),
        t("enviar_enquete", "Enviar enquete (com confirmação)", &confirm_desc("Envia uma enquete."), schema(json!({
            "jid": { "type": "string" },
            "pergunta": { "type": "string", "minLength": 1, "maxLength": 255 },
            "opcoes": { "type": "array", "minItems": 2, "maxItems": 12, "items": { "type": "string", "minLength": 1, "maxLength": 100 } },
            "multipla": { "type": "boolean", "default": false, "description": "Permite marcar mais de uma opção." },
        }), &["jid", "pergunta", "opcoes", "multipla"])),
        t("reagir", "Reagir a uma mensagem (com confirmação)", &confirm_desc("Reage a uma mensagem com um emoji; emoji vazio tira a reação."), schema(json!({
            "jid": { "type": "string" }, "id": { "type": "string", "minLength": 1, "maxLength": 200 }, "emoji": { "type": "string", "maxLength": 32 },
        }), &["jid", "id", "emoji"])),
        t("editar_mensagem", "Editar mensagem (com confirmação)", &confirm_desc("Edita o texto de uma mensagem enviada por você (o WhatsApp aceita até 15 minutos depois do envio)."), schema(json!({
            "jid": { "type": "string" }, "id": { "type": "string", "minLength": 1, "maxLength": 200 }, "texto": { "type": "string", "minLength": 1, "maxLength": 65536 },
        }), &["jid", "id", "texto"])),
        t("encaminhar_mensagem", "Encaminhar mensagem (com confirmação)", &confirm_desc("Encaminha uma mensagem para outra conversa."), schema(json!({
            "jid": { "type": "string", "description": "Conversa de origem." }, "id": { "type": "string", "minLength": 1, "maxLength": 200 }, "para": { "type": "string", "minLength": 1, "maxLength": 200, "description": "JID da conversa de destino." },
        }), &["jid", "id", "para"])),
        t("fixar_mensagem", "Fixar mensagem (com confirmação)", &confirm_desc("Fixa uma mensagem no topo da conversa para todos, ou desafixa."), schema(json!({
            "jid": { "type": "string" }, "id": { "type": "string", "minLength": 1, "maxLength": 200 }, "duracao": { "type": "string", "enum": PIN_CHOICES },
        }), &["jid", "id", "duracao"])),
        t("apagar_mensagem", "Apagar mensagem (com confirmação)", &confirm_desc("Apaga uma mensagem para todos (sem volta) ou só para você."), schema(json!({
            "jid": { "type": "string" }, "id": { "type": "string", "minLength": 1, "maxLength": 200 }, "modo": { "type": "string", "enum": ["todos", "so_para_mim"] },
        }), &["jid", "id", "modo"])),
        t("apagar_conversa", "Apagar conversa (com confirmação)", &confirm_desc("Apaga a conversa inteira deste app e da sua conta (sem volta)."), schema(json!({ "jid": { "type": "string" } }), &["jid"])),
        t("bloquear_contato", "Bloquear contato (com confirmação)", &confirm_desc("Bloqueia ou desbloqueia o contato."), schema(json!({ "jid": { "type": "string" }, "bloquear": { "type": "boolean" } }), &["jid", "bloquear"])),
        t("mensagens_temporarias", "Mensagens temporárias (com confirmação)", &confirm_desc("Liga ou desliga as mensagens temporárias da conversa (todos veem o aviso)."), schema(json!({
            "jid": { "type": "string" }, "duracao": { "type": "string", "enum": EPHEMERAL_CHOICES },
        }), &["jid", "duracao"])),
        t("criar_grupo", "Criar grupo (com confirmação)", &confirm_desc("Cria um grupo com os participantes."), schema(json!({
            "nome": { "type": "string", "minLength": 1, "maxLength": 100 },
            "participantes": { "type": "array", "minItems": 1, "maxItems": 256, "items": { "type": "string" }, "description": "JIDs (número@s.whatsapp.net)." },
        }), &["nome", "participantes"])),
        t("editar_grupo", "Editar grupo (com confirmação)", &confirm_desc("Muda o nome e/ou a descrição do grupo."), schema(json!({
            "jid": { "type": "string" }, "nome": { "type": "string", "minLength": 1, "maxLength": 100 }, "descricao": { "type": "string", "maxLength": 2048 },
        }), &["jid"])),
        t("gerenciar_participantes", "Gerenciar participantes (com confirmação)", &confirm_desc("Adiciona, remove, promove a admin ou rebaixa participantes do grupo."), schema(json!({
            "jid": { "type": "string" },
            "acao": { "type": "string", "enum": ["adicionar", "remover", "promover", "rebaixar"] },
            "participantes": { "type": "array", "minItems": 1, "maxItems": 256, "items": { "type": "string" }, "description": "JIDs (número@s.whatsapp.net)." },
        }), &["jid", "acao", "participantes"])),
        t("sair_do_grupo", "Sair do grupo (com confirmação)", &confirm_desc("Sai do grupo."), schema(json!({ "jid": { "type": "string" } }), &["jid"])),
        t("confirmar_acao", "Confirmar ação", "Executa de verdade uma ação preparada (envio, edição, exclusão...). Só chame depois de mostrar a prévia ao usuário e ele responder que tem certeza, nesta conversa, depois da prévia. O pedido original não vale como confirmação. Código de uso único, vale 10 minutos; se falhar ou vencer, prepare de novo.", schema(json!({
            "codigo": { "type": "string", "minLength": 6, "maxLength": 6, "description": "Código devolvido pela ferramenta que preparou a ação." },
            "respostaDoUsuario": { "type": "string", "minLength": 1, "maxLength": 500, "description": "A resposta do usuário à prévia, palavra por palavra." },
        }), &["codigo", "respostaDoUsuario"])),
        t("cancelar_acao", "Cancelar ação", "Descarta uma ação preparada (o usuário disse não ou pediu mudança).", schema(json!({ "codigo": { "type": "string", "minLength": 1, "maxLength": 6 } }), &["codigo"])),
    ]
    .into_iter()
    .map(|mut tool| {
        let name = s(&tool, "name").unwrap_or("").to_string();
        if !NO_ACCOUNT.contains(&name.as_str()) {
            tool["inputSchema"]["properties"]["conta"] = json!({ "type": "string", "minLength": 1, "description": "Conta do app: id ou nome (de listar_contas). Sem ela, a principal." });
        }
        // Dica de destrutiva: o Claude Code pede permissão se as regras dele não liberarem a ferramenta (não é garantia).
        tool["annotations"] = if name == "confirmar_acao" {
            json!({ "destructiveHint": true, "openWorldHint": true })
        } else if READ_ONLY.contains(&name.as_str()) || CONFIRMED.contains(&name.as_str()) {
            json!({ "readOnlyHint": true })
        } else {
            json!({ "readOnlyHint": false, "destructiveHint": false })
        };
        tool
    })
    .collect()
}

/// Só leem. As de `CONFIRMED` também só preparam (nada muda até `confirmar_acao`).
const READ_ONLY: [&str; 16] = [
    "listar_contas", "listar_conversas", "ler_mensagens", "buscar_mensagens", "ler_midia", "listar_etiquetas", "perfil_contato", "buscar_na_conversa",
    "info_mensagem", "mensagens_favoritas", "listar_lembretes", "listar_contatos", "participantes_grupo", "respostas_rapidas", "cancelar_acao", "resumir_conversa",
];
/// Não escolhem conta: a lista é de todas, e o código já está preso à conta da prévia.
const NO_ACCOUNT: [&str; 3] = ["listar_contas", "confirmar_acao", "cancelar_acao"];
const CONFIRMED: [&str; 18] = [
    "enviar_mensagem", "enviar_arquivo", "enviar_rascunho", "enviar_localizacao", "enviar_contatos", "enviar_enquete", "reagir", "editar_mensagem",
    "encaminhar_mensagem", "fixar_mensagem", "apagar_mensagem", "apagar_conversa", "bloquear_contato", "mensagens_temporarias", "criar_grupo",
    "editar_grupo", "gerenciar_participantes", "sair_do_grupo",
];
const PIN_CHOICES: [&str; 4] = ["24h", "7d", "30d", "desafixar"];
const EPHEMERAL_CHOICES: [&str; 4] = ["desligado", "24h", "7d", "90d"];

fn confirm_desc(what: &str) -> String {
    format!("{what} NÃO executa agora: devolve uma prévia e um código. Mostre a prévia ao usuário, pergunte se ele tem certeza e só depois de um \"sim\" explícito chame confirmar_acao com o código. Use só quando o usuário pedir para fazer direto; para sugerir, use propor_resposta.")
}

/// Valida os argumentos pelo esquema (tipos, limites, enum) e aplica os `default`; devolve a 1ª mensagem de erro.
fn validate(input: &Value, args: &Value) -> Result<Map<String, Value>, String> {
    let given = match args {
        Value::Null => Map::new(),
        Value::Object(m) => m.clone(),
        _ => return Err("Invalid input: expected object".into()),
    };
    let props = input.get("properties").and_then(Value::as_object).cloned().unwrap_or_default();
    let required: HashSet<&str> = input.get("required").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let mut out = Map::new();
    for (name, spec) in &props {
        let value = match given.get(name) {
            Some(v) => v.clone(),
            None => match spec.get("default") {
                Some(d) => d.clone(),
                None if required.contains(name.as_str()) => return Err(format!("{name}: Invalid input: expected {}, received undefined", type_name(spec))),
                None => continue,
            },
        };
        check(name, spec, &value)?;
        out.insert(name.clone(), value);
    }
    Ok(out)
}

/// Parâmetro fora do esquema é erro: `account` no lugar de `conta` sairia pela principal sem aviso.
/// `conta` nas que não escolhem conta é inofensiva: o código já tem a dele.
fn unknown_arg(input: &Value, args: &Value) -> Result<(), String> {
    let unknown = args.as_object().and_then(|m| m.keys().find(|k| *k != "conta" && input["properties"].get(k.as_str()).is_none()));
    unknown.map_or(Ok(()), |k| Err(format!("Parâmetro desconhecido: {k}. Para escolher a conta, use `conta`. Nada foi feito.")))
}

fn type_name(spec: &Value) -> String {
    spec.get("type").and_then(Value::as_str).map(|t| if t == "integer" { "number" } else { t }).unwrap_or("string").into()
}

fn check(name: &str, spec: &Value, v: &Value) -> Result<(), String> {
    if let Some(any) = spec.get("anyOf").and_then(Value::as_array) {
        return if any.iter().any(|a| check(name, a, v).is_ok()) { Ok(()) } else { Err(format!("{name}: Invalid input")) };
    }
    let ty = spec.get("type").and_then(Value::as_str).unwrap_or("");
    let received = match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    let ok = match ty {
        "string" => v.is_string(),
        "integer" => v.as_f64().is_some_and(|f| f.fract() == 0.0),
        "number" => v.is_number(),
        "boolean" => v.is_boolean(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        "null" => v.is_null(),
        _ => true,
    };
    if !ok {
        let want = if ty == "integer" && v.is_number() { "int".to_string() } else { type_name(spec) };
        return Err(format!("{name}: Invalid input: expected {want}, received {received}"));
    }
    if let Some(options) = spec.get("enum").and_then(Value::as_array)
        && !options.contains(v)
    {
        return Err(format!("{name}: Invalid option: expected one of {}", options.iter().map(Value::to_string).collect::<Vec<_>>().join("|")));
    }
    if let Some(t) = v.as_str() {
        let n = t.encode_utf16().count() as u64;
        if let Some(min) = spec.get("minLength").and_then(Value::as_u64)
            && n < min
        {
            return Err(format!("{name}: Too small: expected string to have >={min} characters"));
        }
        if let Some(max) = spec.get("maxLength").and_then(Value::as_u64)
            && n > max
        {
            return Err(format!("{name}: Too big: expected string to have <={max} characters"));
        }
    }
    if let Some(f) = v.as_f64().filter(|_| ty == "integer" || ty == "number") {
        if let Some(min) = spec.get("minimum").and_then(Value::as_f64)
            && f < min
        {
            return Err(format!("{name}: Too small: expected number to be >={min}"));
        }
        if let Some(max) = spec.get("maximum").and_then(Value::as_f64)
            && f > max
        {
            return Err(format!("{name}: Too big: expected number to be <={max}"));
        }
        if spec.get("exclusiveMinimum").and_then(Value::as_f64).is_some_and(|min| f <= min) {
            return Err(format!("{name}: Too small: expected number to be >0"));
        }
    }
    if let Some(a) = v.as_array() {
        if let Some(min) = spec.get("minItems").and_then(Value::as_u64)
            && (a.len() as u64) < min
        {
            return Err(format!("{name}: Too small: expected array to have >={min} items"));
        }
        if let Some(max) = spec.get("maxItems").and_then(Value::as_u64)
            && a.len() as u64 > max
        {
            return Err(format!("{name}: Too big: expected array to have <={max} items"));
        }
        if let Some(item) = spec.get("items") {
            for (i, x) in a.iter().enumerate() {
                check(&format!("{name}[{i}]"), item, x)?;
            }
        }
    }
    if ty == "object" && spec.get("properties").is_some() {
        validate(spec, v).map_err(|e| format!("{name}.{e}"))?;
    }
    Ok(())
}

// ---- ferramentas

fn mime_by_extension(file_name: &str) -> &'static str {
    let ext = Path::new(file_name).extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default();
    match ext.as_str() {
        ".pdf" => "application/pdf",
        ".png" => "image/png",
        ".jpg" | ".jpeg" => "image/jpeg",
        ".gif" => "image/gif",
        ".webp" => "image/webp",
        ".txt" => "text/plain; charset=utf-8",
        ".csv" => "text/csv; charset=utf-8",
        ".mp4" => "video/mp4",
        ".3gp" => "video/3gpp",
        ".ogg" | ".opus" => "audio/ogg",
        ".mp3" => "audio/mpeg",
        ".m4a" => "audio/mp4",
        ".aac" => "audio/aac",
        ".doc" => "application/msword",
        ".docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ".xls" => "application/vnd.ms-excel",
        ".xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ".ppt" => "application/vnd.ms-powerpoint",
        ".pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        ".zip" => "application/zip",
        ".json" => "application/json",
        _ => "application/octet-stream",
    }
}

fn safe_id(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') { c } else { '_' }).collect()
}

fn safe_name(name: &str) -> String {
    name.chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 0x20 { '_' } else { c }).collect()
}

fn string_arg(a: &Map<String, Value>, k: &str) -> String {
    a.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn run_tool(client: &Client, name: &str, a: &Map<String, Value>) -> Result<Tool, String> {
    let jid = string_arg(a, "jid");
    match name {
        "listar_contas" => Ok(text(client.list_accounts()?.to_string())),
        "listar_conversas" => {
            let mut chats = client.chats()?;
            if let Some(status) = a.get("status").and_then(Value::as_str) {
                chats.retain(|c| s(c, "status") == Some(status));
            }
            if let Some(label) = a.get("etiqueta").and_then(Value::as_str).filter(|l| !l.is_empty()) {
                chats.retain(|c| s(c, "label") == Some(label) || c.get("extraLabels").and_then(Value::as_array).is_some_and(|l| l.iter().any(|x| x.as_str() == Some(label))));
            }
            if a.get("soNaoLidas").and_then(Value::as_bool) == Some(true) {
                chats.retain(|c| num(c, "unread") > 0.0 || truthy(c, "markedUnread"));
            }
            let limit = a.get("limite").and_then(Value::as_u64).unwrap_or(30) as usize;
            Ok(text(Value::Array(chats.iter().take(limit).map(chat_summary).collect()).to_string()))
        }
        "ler_mensagens" => {
            let chat = client.chat(&jid)?;
            let messages = client.messages(&jid, a.get("antes").and_then(Value::as_i64), a.get("limite").and_then(Value::as_i64))?;
            if messages.is_empty() {
                return Ok(text("Sem mensagens."));
            }
            let header = chat
                .as_ref()
                .map(|c| {
                    let phone = s(c, "phone").filter(|p| !p.is_empty()).map(|p| format!(" (+{p})")).unwrap_or_default();
                    let label = s(c, "label").filter(|l| !l.is_empty()).map(|l| format!(" · etiqueta {l}")).unwrap_or_default();
                    format!("{}{phone} · status {}{label}\n", s(c, "name").unwrap_or(""), s(c, "status").unwrap_or(""))
                })
                .unwrap_or_default();
            let transcribe = a.get("transcrever").and_then(Value::as_bool) == Some(true);
            let lines: Vec<String> = messages.iter().map(|m| format_message(m, chat.as_ref()) + &transcript_line(client, &jid, m, transcribe)).collect();
            Ok(text(header + &lines.join("\n")))
        }
        "buscar_mensagens" => {
            let hits = client.search(&string_arg(a, "texto"))?;
            let chats = client.chats()?;
            if hits.is_empty() {
                return Ok(text("Nada encontrado."));
            }
            let lines: Vec<String> = hits
                .iter()
                .map(|h| {
                    let chat_jid = s(h, "chatJid").unwrap_or("");
                    let name = chats.iter().find(|c| s(c, "jid") == Some(chat_jid)).and_then(|c| s(c, "name")).unwrap_or(chat_jid);
                    let snippet = s(h, "snippet").unwrap_or("").replace(['\u{2}', '\u{3}'], "**");
                    format!("[{}] {name} ({chat_jid}) {}: {snippet}  #{}", when(num(h, "at") as i64), if truthy(h, "fromMe") { "eu" } else { "contato" }, s(h, "id").unwrap_or(""))
                })
                .collect();
            Ok(text(lines.join("\n")))
        }
        "ler_midia" => {
            let id = string_arg(a, "id");
            let file = client.media(&jid, &id)?;
            if file.mimetype.starts_with("audio/") {
                let cached = client.cached_transcript(&jid, &id).ok().and_then(|c| c.get("text").and_then(Value::as_str).map(String::from));
                let t = match cached {
                    Some(t) => t,
                    None => client.transcribe(&jid, &id)?.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
                };
                return Ok(text(format!("Transcrição do áudio: {t}")));
            }
            if file.mimetype.starts_with("image/") {
                return Ok(Tool { content: vec![json!({ "type": "image", "data": B64.encode(&file.body), "mimeType": file.mimetype })], error: false });
            }
            let dir = std::env::temp_dir().join("whatsapp-inbox-mcp").join(safe_id(&id));
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let base = file.file_name.as_deref().map(|n| n.rsplit(['/', '\\']).next().unwrap_or(n)).filter(|n| !n.is_empty()).unwrap_or("arquivo");
            let path = dir.join(safe_name(base));
            std::fs::write(&path, &file.body).map_err(|e| e.to_string())?;
            Ok(text(format!("Arquivo salvo em {} ({}, {} bytes).", path.display(), file.mimetype, file.body.len())))
        }
        "listar_etiquetas" => Ok(text(client.labels()?.to_string())),
        "perfil_contato" => {
            let chat = client.chat(&jid)?;
            let profile = client.profile(&jid).unwrap_or_else(|e| json!({ "erro": e }));
            Ok(text(json!({ "conversa": chat.as_ref().map(chat_summary), "perfil": profile }).to_string()))
        }
        "marcar_lida" => {
            client.read(&jid)?;
            Ok(text("Conversa marcada como lida."))
        }
        "atualizar_conversa" => {
            let mut patch = Map::new();
            for (arg, field) in [
                ("status", "status"),
                ("etiqueta", "label"),
                ("etiquetasExtras", "extraLabels"),
                ("nota", "note"),
                ("fixada", "pinned"),
                ("arquivada", "archived"),
                ("naoLida", "markedUnread"),
            ] {
                if let Some(v) = a.get(arg) {
                    patch.insert(field.into(), v.clone());
                }
            }
            for (arg, field) in [("silenciarAte", "mutedUntil"), ("adiarAte", "snoozedUntil")] {
                match a.get(arg) {
                    Some(Value::String(iso_text)) => {
                        patch.insert(field.into(), json!(date_ms(arg, iso_text)?));
                    }
                    Some(Value::Null) => {
                        patch.insert(field.into(), Value::Null);
                    }
                    _ => {}
                }
            }
            if patch.is_empty() {
                return Ok(fail("Informe ao menos um campo para mudar."));
            }
            Ok(text(chat_summary(&client.update(&jid, &Value::Object(patch))?).to_string()))
        }
        "abrir_conversa" => Ok(text(chat_summary(&client.open_chat(&string_arg(a, "telefone"))?).to_string())),
        "propor_resposta" => {
            let mut draft = json!({ "text": string_arg(a, "texto"), "source": "claude" });
            if let Some(q) = a.get("citarId") {
                draft["quotedId"] = q.clone();
            }
            client.set_pending_draft(&jid, &draft)?;
            Ok(text(PROPOSED))
        }
        "propor_midia" => {
            let path = string_arg(a, "caminhoArquivo");
            let info = std::fs::metadata(&path).map_err(|e| e.to_string())?;
            if !info.is_file() {
                return Err("O caminho não é um arquivo.".into());
            }
            if info.len() > MAX_MEDIA {
                return Err("Arquivo maior que 100 MB.".into());
            }
            let body = std::fs::read(&path).map_err(|e| e.to_string())?;
            let file_name = Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let draft = json!({ "text": string_arg(a, "legenda"), "source": "claude", "media": { "fileName": file_name, "mimetype": mime_by_extension(&file_name), "data": B64.encode(body) } });
            client.set_pending_draft(&jid, &draft)?;
            Ok(text(PROPOSED))
        }
        "propor_voucher" => {
            let mut voucher = a.clone();
            voucher.remove("jid");
            let legenda = voucher.remove("legenda").unwrap_or(Value::Null);
            client.propose_voucher(&jid, &json!({ "legenda": legenda, "voucher": voucher }))?;
            Ok(text(format!("Voucher gerado. {PROPOSED}")))
        }
        // ---- leitura e organização
        "buscar_na_conversa" => {
            const SHOWN: usize = 20;
            let hits = client.request("GET", &format!("{}/search?q={}", Client::chat_path(&jid), encode(&string_arg(a, "texto"))), None)?;
            let hits = hits.as_array().map(Vec::as_slice).unwrap_or_default();
            if hits.is_empty() {
                return Ok(text("Nada encontrado nesta conversa."));
            }
            let chat = client.chat(&jid)?;
            let mut lines = vec![format!("{} mensagem(ns) encontrada(s){}:", hits.len(), if hits.len() > SHOWN { format!("; as {SHOWN} mais recentes") } else { String::new() })];
            for h in hits.iter().take(SHOWN) {
                // Apagada entre a busca e a leitura: pula, sem derrubar o resultado inteiro.
                if let Ok(info) = client.message_info(&jid, s(h, "id").unwrap_or("")) {
                    lines.push(format_message(&info["message"], chat.as_ref()));
                }
            }
            Ok(text(lines.join("\n")))
        }
        "info_mensagem" => Ok(text(client.message_info(&jid, &string_arg(a, "id"))?.to_string())),
        "carregar_historico" => {
            client.request("POST", &format!("{}/history", Client::chat_path(&jid)), Some(&json!({})))?;
            Ok(text("Pedido enviado ao celular. As mensagens anteriores chegam em alguns segundos; leia de novo com ler_mensagens."))
        }
        "resumir_conversa" => Ok(text(client.request("POST", &format!("{}/summary", Client::chat_path(&jid)), Some(&json!({})))?.to_string())),
        "favoritar_mensagem" => {
            let starred = a.get("favorita").and_then(Value::as_bool).unwrap_or(false);
            client.request("POST", &format!("{}/star", Client::chat_path(&jid)), Some(&json!({ "id": string_arg(a, "id"), "starred": starred })))?;
            Ok(text(if starred { "Mensagem favoritada." } else { "Mensagem tirada das favoritas." }))
        }
        "mensagens_favoritas" => Ok(text(client.request("GET", "/api/starred", None)?.to_string())),
        "listar_lembretes" => Ok(text(client.request("GET", &format!("{}/reminders", Client::chat_path(&jid)), None)?.to_string())),
        "criar_lembrete" => {
            let due = date_ms("quando", &string_arg(a, "quando"))?;
            let r = client.request("POST", &format!("{}/reminders", Client::chat_path(&jid)), Some(&json!({ "dueAt": due, "text": string_arg(a, "texto") })))?;
            Ok(text(format!("Lembrete criado para {}: {r}", when(due))))
        }
        "concluir_lembrete" => {
            // `3.0` passa no "integer" do esquema, mas `as_u64` não o lê.
            let id = a.get("id").and_then(Value::as_f64).unwrap_or(0.0) as u64;
            if a.get("excluir").and_then(Value::as_bool) == Some(true) {
                client.request("DELETE", &format!("/api/reminders/{id}"), None)?;
                Ok(text("Lembrete excluído."))
            } else {
                client.request("POST", &format!("/api/reminders/{id}/done"), Some(&json!({})))?;
                Ok(text("Lembrete concluído."))
            }
        }
        "listar_contatos" => Ok(text(client.request("GET", "/api/contacts", None)?.to_string())),
        "salvar_contato" => {
            let mut body = json!({ "phone": string_arg(a, "telefone"), "firstName": string_arg(a, "nome") });
            if let Some(last) = a.get("sobrenome") {
                body["lastName"] = last.clone();
            }
            Ok(text(format!("Contato salvo: {}", client.request("POST", "/api/contacts", Some(&body))?)))
        }
        "participantes_grupo" => Ok(text(client.request("GET", &format!("{}/participants", Client::chat_path(&jid)), None)?.to_string())),
        "respostas_rapidas" => Ok(text(client.request("GET", "/api/quick-replies", None)?.to_string())),
        // ---- dupla validação
        "confirmar_acao" => client.confirm(&string_arg(a, "codigo"), &string_arg(a, "respostaDoUsuario")),
        "cancelar_acao" => Ok(text(if client.cancel(&string_arg(a, "codigo")) { "Ação descartada; nada foi feito." } else { "Código não encontrado (já usado, vencido ou descartado); nada foi feito." })),
        _ if CONFIRMED.contains(&name) => prepare_tool(client, name, &jid, a),
        _ => Err(format!("Tool {name} not found")),
    }
}

/// Linha extra com a transcrição de um áudio (salva; ou feita agora, se `transcribe`).
fn transcript_line(client: &Client, jid: &str, m: &Value, transcribe: bool) -> String {
    if m.get("media").and_then(|x| s(x, "type")) != Some("audio") || truthy(m, "deleted") {
        return String::new();
    }
    let id = s(m, "id").unwrap_or("");
    let cached = client.cached_transcript(jid, id).ok().and_then(|c| s(&c, "text").map(|t| t.trim().to_string()));
    let result = match cached {
        Some(t) => Ok(t),
        None if transcribe => client.transcribe(jid, id).map(|v| s(&v, "text").unwrap_or("").trim().to_string()),
        None => return "\n    ↳ sem transcrição (use transcrever=true ou ler_midia)".into(),
    };
    match result {
        Ok(t) if t.is_empty() => "\n    ↳ transcrição: (sem fala reconhecida)".into(),
        Ok(t) => format!("\n    ↳ transcrição: {t}"),
        Err(e) => format!("\n    ↳ transcrição falhou: {e}"),
    }
}

/// Data e hora ISO 8601 (sem fuso vale -03:00). Só a data é recusada: o `Date.parse` a lê em UTC, 21h da véspera em São Paulo.
fn date_ms(arg: &str, value: &str) -> Result<i64, String> {
    let value = value.trim();
    let invalid = || format!("{arg}: data inválida; use data e hora ISO 8601, ex.: 2026-12-08T09:00:00-03:00.");
    if !value.contains('T') {
        return Err(invalid());
    }
    crate::voucher::parse_date_ms(value).ok_or_else(invalid)
}

/// "Ana (+5511...)" ou "grupo X"; também confere que a conversa existe antes de preparar.
fn who(client: &Client, jid: &str) -> Result<String, String> {
    let chat = client.chat(jid)?.ok_or("Conversa não encontrada.")?;
    let phone = s(&chat, "phone").filter(|p| !p.is_empty()).map(|p| format!(" (+{p})")).unwrap_or_default();
    Ok(format!("{}{}{phone}", if truthy(&chat, "isGroup") { "grupo " } else { "" }, s(&chat, "name").filter(|n| !n.is_empty()).unwrap_or(jid)))
}

/// Como `who`, mas recusa conversa que não é grupo antes da prévia (o app só recusaria depois do "sim").
fn group(client: &Client, jid: &str) -> Result<String, String> {
    if !jid.ends_with("@g.us") {
        return Err("Esta conversa não é um grupo.".into());
    }
    who(client, jid)
}

/// A mensagem alvo como aparece em ler_mensagens; 404 do app vira "Mensagem não encontrada".
fn target(client: &Client, jid: &str, id: &str) -> Result<String, String> {
    let info = client.message_info(jid, id)?;
    let chat = client.chat(jid)?;
    Ok(format_message(&info["message"], chat.as_ref()))
}

/// Põe `citarId` no corpo e devolve a linha "Respondendo a: ..." da prévia (vazia sem citação).
fn with_quote(client: &Client, jid: &str, a: &Map<String, Value>, body: &mut Value) -> Result<String, String> {
    let Some(q) = a.get("citarId").and_then(Value::as_str) else { return Ok(String::new()) };
    body["quotedId"] = json!(q);
    Ok(format!("\nRespondendo a: {}", target(client, jid, q)?))
}

fn jids_text(v: &Value) -> String {
    v.as_array().map(|p| p.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default()
}

fn quoted_block(t: &str) -> String {
    format!("\n-----\n{t}\n-----")
}

/// Monta a chamada da ação e a prévia em português; quem executa é `confirmar_acao`.
fn prepare_tool(client: &Client, name: &str, jid: &str, a: &Map<String, Value>) -> Result<Tool, String> {
    const IRREVERSIBLE: &str = "\nAtenção: não tem volta.";
    let chat = Client::chat_path(jid);
    let id = string_arg(a, "id");
    let (method, path, body, summary, done): (&'static str, String, Option<Value>, String, &str) = match name {
        "enviar_mensagem" => {
            let texto = string_arg(a, "texto");
            let mut body = json!({ "text": texto });
            let quote = with_quote(client, jid, a, &mut body)?;
            let mut notice = String::new();
            if let Some(m) = a.get("mencionar") {
                body["mentions"] = m.clone();
                let names = jids_text(m);
                if !names.is_empty() {
                    notice += &format!("\nMenciona: {names}");
                }
            }
            if a.get("mencionarTodos").and_then(Value::as_bool) == Some(true) {
                body["mentionAll"] = json!(true);
                notice += "\nMenciona o grupo inteiro (todos são notificados).";
            }
            (
                "POST",
                format!("{chat}/send"),
                Some(body),
                format!("Enviar mensagem para {}:{}{quote}{notice}", who(client, jid)?, quoted_block(&texto)),
                "Mensagem enviada.",
            )
        }
        "enviar_arquivo" => {
            let path = string_arg(a, "caminhoArquivo");
            let info = std::fs::metadata(&path).map_err(|e| e.to_string())?;
            if !info.is_file() {
                return Err("O caminho não é um arquivo.".into());
            }
            if info.len() > MAX_MEDIA {
                return Err("Arquivo maior que 100 MB.".into());
            }
            let data = std::fs::read(&path).map_err(|e| e.to_string())?;
            let file_name = Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mime = mime_by_extension(&file_name);
            let legenda = string_arg(a, "legenda");
            let mut body = json!({ "fileName": file_name, "mimetype": mime, "data": B64.encode(&data) });
            if !legenda.trim().is_empty() {
                body["caption"] = json!(legenda);
            }
            let quote = with_quote(client, jid, a, &mut body)?;
            let caption = if legenda.trim().is_empty() { " (sem legenda)".to_string() } else { format!(", com a legenda:{}", quoted_block(&legenda)) };
            (
                "POST",
                format!("{chat}/send-media"),
                Some(body),
                format!("Enviar o arquivo {file_name} ({mime}, {} KB) para {}{caption}{quote}", data.len().div_ceil(1024), who(client, jid)?),
                "Arquivo enviado.",
            )
        }
        "enviar_rascunho" => {
            let c = client.chat(jid)?.ok_or("Conversa não encontrada.")?;
            let draft = c.get("pendingDraft").filter(|d| d.is_object()).ok_or("Esta conversa não tem rascunho pendente.")?;
            let attach = if truthy(draft, "hasMedia") { " (com anexo)" } else { "" };
            (
                "POST",
                format!("{chat}/pending-draft/send"),
                Some(json!({})),
                format!("Enviar o rascunho pendente{attach} para {}, como estiver no app na hora da confirmação:{}", who(client, jid)?, quoted_block(s(draft, "text").unwrap_or(""))),
                "Rascunho enviado.",
            )
        }
        "enviar_localizacao" => {
            let mut body = json!({ "lat": a.get("latitude"), "lng": a.get("longitude") });
            if let Some(n) = a.get("nome") {
                body["name"] = n.clone();
            }
            if let Some(e) = a.get("endereco") {
                body["address"] = e.clone();
            }
            let label = [string_arg(a, "nome"), string_arg(a, "endereco")].into_iter().filter(|x| !x.trim().is_empty()).collect::<Vec<_>>().join(" · ");
            (
                "POST",
                format!("{chat}/location"),
                Some(body),
                format!("Enviar localização para {}: {}, {}{}", who(client, jid)?, a.get("latitude").unwrap_or(&Value::Null), a.get("longitude").unwrap_or(&Value::Null), if label.is_empty() { String::new() } else { format!(" ({label})") }),
                "Localização enviada.",
            )
        }
        "enviar_contatos" => {
            let list = a.get("contatos").and_then(Value::as_array).cloned().unwrap_or_default();
            let contacts: Vec<Value> = list.iter().map(|c| json!({ "name": c.get("nome"), "phone": c.get("telefone") })).collect();
            let names: Vec<String> = list.iter().map(|c| format!("{} (+{})", s(c, "nome").unwrap_or(""), s(c, "telefone").unwrap_or(""))).collect();
            ("POST", format!("{chat}/send-contacts"), Some(json!({ "contacts": contacts })), format!("Enviar para {} os contatos: {}", who(client, jid)?, names.join(", ")), "Contatos enviados.")
        }
        "enviar_enquete" => {
            let options = a.get("opcoes").cloned().unwrap_or(json!([]));
            let multiple = a.get("multipla").and_then(Value::as_bool) == Some(true);
            let listed: Vec<String> = options.as_array().map(|o| o.iter().filter_map(Value::as_str).map(|x| format!("• {x}")).collect()).unwrap_or_default();
            (
                "POST",
                format!("{chat}/poll"),
                Some(json!({ "question": string_arg(a, "pergunta"), "options": options, "multiple": multiple })),
                format!("Enviar enquete para {} ({}):{}", who(client, jid)?, if multiple { "várias respostas" } else { "uma resposta" }, quoted_block(&format!("{}\n{}", string_arg(a, "pergunta"), listed.join("\n")))),
                "Enquete enviada.",
            )
        }
        "reagir" => {
            let emoji = string_arg(a, "emoji");
            let what = if emoji.is_empty() { "Tirar a reação de".to_string() } else { format!("Reagir com {emoji} a") };
            ("POST", format!("{chat}/react"), Some(json!({ "id": id, "emoji": emoji })), format!("{what} esta mensagem em {}:\n{}", who(client, jid)?, target(client, jid, &id)?), "Reação enviada.")
        }
        "editar_mensagem" => {
            let texto = string_arg(a, "texto");
            (
                "POST",
                format!("{chat}/edit"),
                Some(json!({ "id": id, "text": texto })),
                format!("Editar esta mensagem em {} (o contato vê \"editada\"):\n{}\nNovo texto:{}", who(client, jid)?, target(client, jid, &id)?, quoted_block(&texto)),
                "Mensagem editada.",
            )
        }
        "encaminhar_mensagem" => {
            let to = string_arg(a, "para");
            ("POST", format!("{chat}/forward"), Some(json!({ "id": id, "to": to })), format!("Encaminhar para {} esta mensagem de {}:\n{}", who(client, &to)?, who(client, jid)?, target(client, jid, &id)?), "Mensagem encaminhada.")
        }
        "fixar_mensagem" => {
            let (seconds, label) = match string_arg(a, "duracao").as_str() {
                "24h" => (json!(86_400), "por 24 horas"),
                "7d" => (json!(604_800), "por 7 dias"),
                "30d" => (json!(2_592_000), "por 30 dias"),
                _ => (Value::Null, ""),
            };
            let what = if seconds.is_null() { "Desafixar".to_string() } else { format!("Fixar {label}, para todos,") };
            ("POST", format!("{chat}/pin"), Some(json!({ "id": id, "seconds": seconds })), format!("{what} esta mensagem em {}:\n{}", who(client, jid)?, target(client, jid, &id)?), "Feito.")
        }
        "apagar_mensagem" => {
            let everyone = string_arg(a, "modo") == "todos";
            (
                "POST",
                format!("{chat}/delete"),
                Some(json!({ "id": id, "mode": if everyone { "everyone" } else { "me" } })),
                format!("Apagar {} esta mensagem em {}:\n{}{IRREVERSIBLE}", if everyone { "PARA TODOS" } else { "só para mim" }, who(client, jid)?, target(client, jid, &id)?),
                "Mensagem apagada.",
            )
        }
        "apagar_conversa" => ("DELETE", chat, None, format!("Apagar a conversa inteira com {} (deste app e da sua conta).{IRREVERSIBLE}", who(client, jid)?), "Conversa apagada."),
        "bloquear_contato" => {
            let block = a.get("bloquear").and_then(Value::as_bool) == Some(true);
            ("POST", format!("{chat}/block"), Some(json!({ "blocked": block })), format!("{} {}.", if block { "Bloquear" } else { "Desbloquear" }, who(client, jid)?), if block { "Contato bloqueado." } else { "Contato desbloqueado." })
        }
        "mensagens_temporarias" => {
            let (seconds, label) = match string_arg(a, "duracao").as_str() {
                "24h" => (86_400, "ligar com 24 horas"),
                "7d" => (604_800, "ligar com 7 dias"),
                "90d" => (7_776_000, "ligar com 90 dias"),
                _ => (0, "desligar"),
            };
            ("POST", format!("{chat}/ephemeral"), Some(json!({ "seconds": seconds })), format!("Mensagens temporárias em {}: {label} (todos veem o aviso).", who(client, jid)?), "Mensagens temporárias atualizadas.")
        }
        "criar_grupo" => {
            let participants = a.get("participantes").cloned().unwrap_or(json!([]));
            let n = participants.as_array().map_or(0, Vec::len);
            (
                "POST",
                "/api/groups".into(),
                Some(json!({ "subject": string_arg(a, "nome"), "participants": participants })),
                format!("Criar o grupo \"{}\" com {n} participante(s): {}", string_arg(a, "nome"), jids_text(&participants)),
                "Grupo criado.",
            )
        }
        "editar_grupo" => {
            let mut body = json!({});
            let mut parts = Vec::new();
            if let Some(n) = a.get("nome").and_then(Value::as_str) {
                body["subject"] = json!(n);
                parts.push(format!("nome para \"{n}\""));
            }
            if let Some(d) = a.get("descricao").and_then(Value::as_str) {
                body["description"] = json!(d);
                parts.push(format!("descrição para:{}", quoted_block(d)));
            }
            if parts.is_empty() {
                return Err("Informe nome ou descrição.".into());
            }
            ("POST", format!("{chat}/group-info"), Some(body), format!("Mudar em {}: {}", group(client, jid)?, parts.join("; ")), "Grupo atualizado.")
        }
        "gerenciar_participantes" => {
            let (action, label) = match string_arg(a, "acao").as_str() {
                "adicionar" => ("add", "Adicionar a"),
                "remover" => ("remove", "Remover de"),
                "promover" => ("promote", "Promover a admin em"),
                _ => ("demote", "Tirar de admin em"),
            };
            let participants = a.get("participantes").cloned().unwrap_or(json!([]));
            let list = jids_text(&participants);
            ("POST", format!("{chat}/participants"), Some(json!({ "action": action, "participants": participants })), format!("{label} {}: {list}", group(client, jid)?), "Participantes atualizados.")
        }
        "sair_do_grupo" => ("POST", format!("{chat}/leave"), Some(json!({})), format!("Sair de {}.", group(client, jid)?), "Você saiu do grupo."),
        _ => return Err(format!("Tool {name} not found")),
    };
    if name == "enviar_mensagem" && client.is_direct(jid) {
        client.request(method, &path, body.as_ref())?;
        return Ok(text(format!("{done} Envio direto: contato liberado em {DIRECT_ENV}, sem confirmação.\n{summary}")));
    }
    client.prepare(method, path, body, summary, done)
}

// ---- protocolo

fn reply(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_error(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Trata uma mensagem JSON-RPC; `None` para notificações (sem resposta).
pub fn handle(client: &Client, msg: &Value) -> Option<Value> {
    let id = msg.get("id")?;
    let method = s(msg, "method").unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => {
            let asked = s(&params, "protocolVersion").unwrap_or("");
            let version = if PROTOCOLS.contains(&asked) { asked } else { PROTOCOLS[0] };
            reply(id, json!({ "protocolVersion": version, "capabilities": { "tools": { "listChanged": true } }, "serverInfo": { "name": "whatsapp-inbox", "version": "1.0.0" } }))
        }
        "ping" => reply(id, json!({})),
        "tools/list" => reply(id, json!({ "tools": tools() })),
        "tools/call" => {
            let name = s(&params, "name").unwrap_or("");
            let Some(spec) = tools().into_iter().find(|t| s(t, "name") == Some(name)) else {
                return Some(rpc_error(id, -32602, &format!("MCP error -32602: Tool {name} not found")));
            };
            let result = match validate(&spec["inputSchema"], params.get("arguments").unwrap_or(&Value::Null)) {
                Err(e) => fail(format!("MCP error -32602: Invalid arguments for tool {name}: {e}")),
                Ok(mut args) => unknown_arg(&spec["inputSchema"], &params["arguments"])
                    .and_then(|()| match args.remove("conta").as_ref().and_then(Value::as_str) {
                        Some(conta) => client.select(conta),
                        None => Ok(client.clone()),
                    })
                    .and_then(|c| {
                        let mut tool = run_tool(&c, name, &args)?;
                        // Grava sem prévia: a resposta diz em qual conta, já que o mesmo id ou telefone pode existir em várias.
                        if ![&READ_ONLY[..], &CONFIRMED, &NO_ACCOUNT].concat().contains(&name) {
                            tool.content.push(json!({ "type": "text", "text": format!("Na conta: {}.", c.account()?.name) }));
                        }
                        Ok(tool)
                    })
                    .unwrap_or_else(fail),
            };
            let mut out = json!({ "content": result.content });
            if result.error {
                out["isError"] = Value::Bool(true);
            }
            reply(id, out)
        }
        _ => rpc_error(id, -32601, "Method not found"),
    })
}

/// Lê linhas de `input` e escreve as respostas em `output` até o fim da entrada.
pub fn serve(client: &Client, input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(client, &msg),
            Err(_) => Some(rpc_error(&Value::Null, -32700, "Parse error")),
        };
        if let Some(r) = response {
            writeln!(output, "{r}")?;
            output.flush()?;
        }
    }
    Ok(())
}

/// Entrada do subcomando `mcp`: stdio com o arquivo de descoberta de `INBOX_MCP_FILE` (ou o padrão).
pub fn run_stdio() -> std::io::Result<()> {
    let client = Client::new(default_file()).with_direct(&std::env::var(DIRECT_ENV).unwrap_or_default());
    serve(&client, std::io::stdin().lock(), std::io::stdout().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unavailable() -> Client {
        Client::new(std::env::temp_dir().join("inbox-mcp-inexistente").join("mcp.json"))
    }

    #[test]
    fn datas() {
        // 2026-12-06T10:30:00Z = 07:30 em São Paulo.
        let ms = 1_796_553_000_000;
        assert_eq!(iso(ms), "2026-12-06T10:30:00.000Z");
        assert_eq!(when(ms), "06/12 07:30");
    }

    #[test]
    fn protocolo() {
        let c = unavailable();
        let init = handle(&c, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}})).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(init["result"]["serverInfo"]["name"], "whatsapp-inbox");
        assert!(handle(&c, &json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
        let list = handle(&c, &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 46);
        let names: Vec<&str> = tools.iter().filter_map(|t| s(t, "name")).collect();
        assert!(CONFIRMED.iter().chain(READ_ONLY.iter()).all(|n| names.contains(n)), "lista de ferramentas desatualizada");
        for t in tools {
            let name = s(t, "name").unwrap();
            assert_eq!(t["inputSchema"]["properties"]["conta"].is_object(), !NO_ACCOUNT.contains(&name), "{name}");
        }
        let confirm = tools.iter().find(|t| s(t, "name") == Some("confirmar_acao")).unwrap();
        assert_eq!(confirm["annotations"]["destructiveHint"], true);
        let bad = handle(&c, &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"buscar_mensagens","arguments":{"texto":""}}})).unwrap();
        assert_eq!(bad["result"]["isError"], true);
        assert!(bad["result"]["content"][0]["text"].as_str().unwrap().contains("Too small"));
        // Sem o app aberto, cada ferramenta avisa.
        let off = handle(&c, &json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"listar_etiquetas","arguments":{}}})).unwrap();
        assert_eq!(off["result"]["content"][0]["text"], format!("Erro: {INBOX_UNAVAILABLE}"));
        assert_eq!(handle(&c, &json!({"jsonrpc":"2.0","id":5,"method":"x"})).unwrap()["error"]["code"], -32601);
    }

    const JID: &str = "5511999990000@s.whatsapp.net";
    const CHAT: &str = "/api/chats/5511999990000%40s.whatsapp.net";

    /// App de mentira na porta local: responde pela rota e anota cada pedido como "MÉTODO caminho corpo".
    fn fake_app(routes: fn(&str, &str) -> Option<String>) -> (Client, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let dir = std::env::temp_dir().join(format!("inbox-mcp-teste-{port}"));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mcp.json");
        crate::mcp::write_file(&file, &crate::mcp::McpInfo { port, token: "b".repeat(64), account: "t".into(), pid: 1, accounts: Vec::new() }).unwrap();
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = log.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut len = 0;
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                reader.read_exact(&mut body).unwrap();
                let mut parts = first.split_whitespace();
                let (m, p) = (parts.next().unwrap().to_string(), parts.next().unwrap().to_string());
                seen.lock().unwrap().push(format!("{m} {p} {}", String::from_utf8_lossy(&body)));
                let connected = || (p == "/api/state").then(|| state("conectado", "551230000000"));
                let (status, out) = match routes(&m, &p).or_else(connected) {
                    Some(b) => ("200 OK", b),
                    None => ("404 Not Found", json!({ "error": "Mensagem não encontrada." }).to_string()),
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}", out.len());
            }
        });
        (Client::new(file), log)
    }

    fn state(status: &str, phone: &str) -> String {
        json!({ "connection": { "status": status, "me": format!("{phone}@s.whatsapp.net") } }).to_string()
    }

    /// App com três contas: "principal" (+551230000000), "c2" e "c3" (que não subiu). Devolve os pedidos de cada uma das duas primeiras.
    fn fake_accounts(second: fn(&str, &str) -> Option<String>) -> (Client, impl Fn() -> (Vec<String>, Vec<String>)) {
        let (c, log1) = fake_app(|m, p| if (m, p) == ("GET", "/api/chats") { chats() } else { (m == "POST").then(|| "{}".into()) });
        let (c2, log2) = fake_app(second);
        let account = |id: &str, name: &str, active, port| McpAccount { id: id.into(), name: name.into(), active, port, token: "b".repeat(64) };
        let (p1, p2) = (c.account().unwrap().port, c2.account().unwrap().port);
        let list = vec![account("principal", "Principal", false, p1), account("c2", "Conta 2", true, p2), account("c3", "Conta 3", false, 0)];
        crate::mcp::write_file(&c.file, &crate::mcp::McpInfo::for_accounts(list).unwrap()).unwrap();
        let sends = move || {
            let of = |log: &std::sync::Mutex<Vec<String>>| log.lock().unwrap().iter().filter(|l| l.contains("/send")).cloned().collect();
            (of(&log1), of(&log2))
        };
        (c, sends)
    }

    fn second_account(m: &str, p: &str) -> Option<String> {
        match (m, p) {
            ("GET", "/api/state") => Some(state("conectado", "5512988887777")),
            ("GET", "/api/chats") => Some(json!([{ "jid": JID, "name": "Ana da 2", "phone": "5511999990000", "isGroup": false, "status": "aberta" }]).to_string()),
            ("POST", _) => Some("{}".into()),
            _ => None,
        }
    }

    fn body(r: &Value) -> String {
        r["content"][0]["text"].as_str().unwrap().to_string()
    }

    fn code_of(r: &Value) -> String {
        body(r).split("Código: ").nth(1).unwrap()[..6].to_string()
    }

    #[test]
    fn lista_as_contas_sem_segredo() {
        let (c, _) = fake_accounts(second_account);
        let t = body(&call(&c, "listar_contas", json!({})));
        assert!(!t.contains("bbbb") && !t.contains("token") && !t.contains("port"), "{t}");
        assert_eq!(
            serde_json::from_str::<Value>(&t).unwrap(),
            json!([
                { "id": "principal", "nome": "Principal", "numero": "551230000000", "conectada": true, "situacao": "conectado", "ativa": false, "principal": true },
                { "id": "c2", "nome": "Conta 2", "numero": "5512988887777", "conectada": true, "situacao": "conectado", "ativa": true, "principal": false },
                { "id": "c3", "nome": "Conta 3", "numero": "", "conectada": false, "situacao": "fora do ar", "ativa": false, "principal": false },
            ])
        );
    }

    #[test]
    fn escolhe_a_conta_por_id_ou_nome_e_a_principal_por_padrao() {
        let (c, _) = fake_accounts(second_account);
        for args in [json!({}), json!({ "conta": "principal" })] {
            let t = body(&call(&c, "listar_conversas", args));
            assert!(t.contains("\"Ana\""), "{t}");
        }
        for conta in ["c2", "Conta 2", " conta 2 "] {
            let t = body(&call(&c, "listar_conversas", json!({ "conta": conta })));
            assert!(t.contains("Ana da 2"), "{t}");
        }
    }

    #[test]
    fn codigo_preso_a_conta_da_previa() {
        let (c, sends) = fake_accounts(second_account);
        let two = call(&c, "enviar_mensagem", json!({ "jid": JID, "texto": "da dois", "conta": "Conta 2" }));
        let one = call(&c, "enviar_mensagem", json!({ "jid": JID, "texto": "da um" }));
        assert!(body(&two).contains("Pela conta: Conta 2 (+5512988887777)"), "{two}");
        assert!(body(&one).contains("Pela conta: Principal (+551230000000)"), "{one}");
        assert_eq!(sends(), (vec![], vec![]));
        let confirm = |r: &Value| call(&c, "confirmar_acao", json!({ "codigo": code_of(r), "respostaDoUsuario": "sim" }));
        assert!(body(&confirm(&two)).contains("Conta 2"));
        assert_eq!((sends().0.len(), sends().1.len()), (0, 1), "só a Conta 2 envia");
        confirm(&one);
        assert_eq!((sends().0.len(), sends().1.len()), (1, 1));
        // Cancelar vale para qualquer conta.
        let two = call(&c, "enviar_mensagem", json!({ "jid": JID, "texto": "x", "conta": "c2" }));
        assert!(body(&call(&c, "cancelar_acao", json!({ "codigo": code_of(&two) }))).starts_with("Ação descartada"));
        assert_eq!(confirm(&two)["isError"], true);
        // Conta removida (ou renomeada para outra) entre a prévia e o "sim": não sai por nenhuma.
        let two = call(&c, "enviar_mensagem", json!({ "jid": JID, "texto": "x", "conta": "c2" }));
        let mut info = read_file(&c.file).unwrap();
        info.accounts.remove(1);
        crate::mcp::write_file(&c.file, &info).unwrap();
        assert_eq!(confirm(&two)["isError"], true);
        assert_eq!((sends().0.len(), sends().1.len()), (1, 1));
    }

    #[test]
    fn numero_trocado_depois_da_previa_nao_envia() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static SWAPPED: AtomicBool = AtomicBool::new(false);
        let (c, sends) = fake_accounts(|m, p| match (m, p) {
            ("GET", "/api/state") if SWAPPED.load(Ordering::SeqCst) => Some(state("conectado", "5512900000000")),
            _ => second_account(m, p),
        });
        let r = call(&c, "enviar_mensagem", json!({ "jid": JID, "texto": "x", "conta": "c2" }));
        SWAPPED.store(true, Ordering::SeqCst);
        let r = call(&c, "confirmar_acao", json!({ "codigo": code_of(&r), "respostaDoUsuario": "sim" }));
        assert!(body(&r).contains("trocou de número"), "{r}");
        assert_eq!(sends(), (vec![], vec![]));
    }

    #[test]
    fn conta_invalida_ou_fora_do_ar_nao_usa_outra() {
        let (c, sends) = fake_accounts(|m, p| if p == "/api/state" { Some(state("reconectando", "5512988887777")) } else { second_account(m, p) });
        let send = |conta: &str| call(&c, "enviar_mensagem", json!({ "jid": JID, "texto": "x", "conta": conta }));
        for (conta, aviso) in [("Conta 9", "não existe no app"), ("c2", "não está conectada"), ("c3", "não está funcionando")] {
            let r = send(conta);
            assert_eq!(r["isError"], true, "{r}");
            assert!(body(&r).contains(aviso), "{r}");
        }
        // Nome repetido: pede o id em vez de escolher.
        let mut info = read_file(&c.file).unwrap();
        info.accounts[2].name = "Conta 2".into();
        crate::mcp::write_file(&c.file, &info).unwrap();
        assert!(body(&send("Conta 2")).contains("mais de uma conta"));
        assert!(c.pending.borrow().is_empty());
        assert_eq!(sends(), (vec![], vec![]));
    }

    #[test]
    fn parametro_com_nome_errado_nao_cai_na_principal() {
        let (c, sends) = fake_accounts(second_account);
        let c = c.with_direct("5511999990000");
        let r = call(&c, "enviar_mensagem", json!({ "jid": JID, "texto": "x", "account": "c2" }));
        assert!(r["isError"] == true && body(&r).contains("Parâmetro desconhecido: account"), "{r}");
        assert_eq!(sends(), (vec![], vec![]));
    }

    #[test]
    fn gravacao_sem_previa_diz_a_conta() {
        let (c, _) = fake_accounts(second_account);
        for (args, nome) in [(json!({ "id": 1 }), "Principal"), (json!({ "id": 1, "conta": "c2" }), "Conta 2")] {
            let r = call(&c, "concluir_lembrete", args);
            assert_eq!(r["content"][1]["text"], format!("Na conta: {nome}."), "{r}");
        }
    }

    #[test]
    fn envio_direto_so_pela_principal() {
        let (c, sends) = fake_accounts(second_account);
        let c = c.with_direct("5511999990000");
        assert!(body(&call(&c, "enviar_mensagem", json!({ "jid": JID, "texto": "x", "conta": "c2" }))).starts_with("NADA FOI FEITO"));
        assert_eq!(sends(), (vec![], vec![]));
    }

    fn call(c: &Client, name: &str, args: Value) -> Value {
        handle(c, &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}})).unwrap()["result"].clone()
    }

    fn chats() -> Option<String> {
        Some(json!([{ "jid": JID, "name": "Ana", "phone": "5511999990000", "isGroup": false, "status": "aberta" }]).to_string())
    }

    #[test]
    fn envio_so_depois_da_confirmacao() {
        let (c, log) = fake_app(|m, p| match (m, p) {
            ("GET", "/api/chats") => chats(),
            ("POST", p) if p == format!("{CHAT}/send") => Some("{}".into()),
            _ => None,
        });
        let sends = || log.lock().unwrap().iter().filter(|l| l.contains("/send")).cloned().collect::<Vec<_>>();
        let prep = call(&c, "enviar_mensagem", json!({ "jid": JID, "texto": "Carro confirmado às 8h." }));
        let t = prep["content"][0]["text"].as_str().unwrap().to_string();
        assert!(t.starts_with("NADA FOI FEITO AINDA"), "{t}");
        assert!(t.contains("Ana (+5511999990000)") && t.contains("Carro confirmado às 8h."), "{t}");
        assert!(sends().is_empty(), "preparar não pode enviar");
        let code = t.split("Código: ").nth(1).unwrap()[..6].to_string();

        assert_eq!(call(&c, "confirmar_acao", json!({ "codigo": "ZZZZZZ", "respostaDoUsuario": "sim" }))["isError"], true);
        assert!(sends().is_empty());

        let ok = call(&c, "confirmar_acao", json!({ "codigo": code.to_lowercase(), "respostaDoUsuario": "sim, pode enviar" }));
        assert_eq!(ok["isError"], Value::Null, "{ok}");
        assert!(ok["content"][0]["text"].as_str().unwrap().starts_with("Mensagem enviada."));
        assert_eq!(sends(), vec![format!("POST {CHAT}/send {{\"text\":\"Carro confirmado às 8h.\"}}")]);

        // Uso único: o mesmo código não envia de novo.
        assert_eq!(call(&c, "confirmar_acao", json!({ "codigo": code, "respostaDoUsuario": "sim" }))["isError"], true);
        assert_eq!(sends().len(), 1);

        // Cancelada, a ação não executa.
        let prep = call(&c, "apagar_conversa", json!({ "jid": JID }));
        let t = prep["content"][0]["text"].as_str().unwrap().to_string();
        assert!(t.contains("não tem volta"), "{t}");
        let code = t.split("Código: ").nth(1).unwrap()[..6].to_string();
        assert!(call(&c, "cancelar_acao", json!({ "codigo": code }))["content"][0]["text"].as_str().unwrap().starts_with("Ação descartada"));
        assert_eq!(call(&c, "confirmar_acao", json!({ "codigo": code, "respostaDoUsuario": "sim" }))["isError"], true);
        assert!(!log.lock().unwrap().iter().any(|l| l.starts_with("DELETE")));
    }

    #[test]
    fn envio_direto_so_para_telefone_liberado() {
        let (c, log) = fake_app(|m, p| match (m, p) {
            ("GET", "/api/chats") => chats(),
            ("POST", p) if p.ends_with("/send") => Some("{}".into()),
            _ => None,
        });
        let c = c.with_direct(" +55 11 99999-0000 , 5511888880000");
        let sends = || log.lock().unwrap().iter().filter(|l| l.contains("/send")).cloned().collect::<Vec<_>>();
        let ok = call(&c, "enviar_mensagem", json!({ "jid": JID, "texto": "Oi!" }));
        assert!(ok["content"][0]["text"].as_str().unwrap().starts_with("Mensagem enviada. Envio direto"), "{ok}");
        assert_eq!(sends(), vec![format!("POST {CHAT}/send {{\"text\":\"Oi!\"}}")]);
        // Telefone fora da lista e grupo continuam pedindo confirmação.
        for jid in ["5511777770000@s.whatsapp.net", "5511999990000-123@g.us"] {
            let t = call(&c, "enviar_mensagem", json!({ "jid": jid, "texto": "x" }));
            assert!(t["content"][0]["text"].as_str().unwrap_or_default().starts_with("NADA FOI FEITO") || t["isError"] == true, "{t}");
        }
        assert_eq!(sends().len(), 1);
        // Outras ações do mesmo contato seguem com prévia.
        let t = call(&c, "apagar_conversa", json!({ "jid": JID }));
        assert!(t["content"][0]["text"].as_str().unwrap().starts_with("NADA FOI FEITO"), "{t}");
    }

    #[test]
    fn conversa_inexistente_nao_prepara() {
        let (c, _) = fake_app(|m, p| if (m, p) == ("GET", "/api/chats") { chats() } else { None });
        let r = call(&c, "enviar_mensagem", json!({ "jid": "x@s.whatsapp.net", "texto": "oi" }));
        assert_eq!(r["isError"], true);
        assert!(c.pending.borrow().is_empty());
        // Ação de grupo numa conversa individual: recusada antes da prévia.
        let r = call(&c, "sair_do_grupo", json!({ "jid": JID }));
        assert_eq!(r["isError"], true);
        assert!(c.pending.borrow().is_empty());
    }

    #[test]
    fn data_sem_hora_recusada() {
        assert!(date_ms("quando", "2026-12-08").is_err(), "só a data seria 21h da véspera em São Paulo");
        assert_eq!(date_ms("quando", "2026-12-08T09:00:00").unwrap(), date_ms("quando", "2026-12-08T09:00:00-03:00").unwrap());
    }

    #[test]
    fn transcricao_na_leitura() {
        let (c, log) = fake_app(|m, p| match (m, p) {
            ("GET", "/api/chats") => chats(),
            ("GET", p) if p.starts_with(&format!("{CHAT}/messages")) => Some(
                json!([
                    { "id": "A1", "at": 1_796_553_000_000_i64, "fromMe": false, "text": "", "media": { "type": "audio", "seconds": 5 } },
                    { "id": "A2", "at": 1_796_553_060_000_i64, "fromMe": false, "text": "", "media": { "type": "audio", "seconds": 3 } },
                ])
                .to_string(),
            ),
            ("GET", p) if p.ends_with("/A1") => Some(json!({ "text": " quero um carro amanhã " }).to_string()),
            ("GET", p) if p.ends_with("/A2") => Some(json!({ "text": null }).to_string()),
            ("POST", p) if p.ends_with("/A2") => Some(json!({ "text": "às oito" }).to_string()),
            _ => None,
        });
        let r = call(&c, "ler_mensagens", json!({ "jid": JID }));
        let t = r["content"][0]["text"].as_str().unwrap();
        assert!(t.contains("#A1\n    ↳ transcrição: quero um carro amanhã\n"), "{t}");
        assert!(t.contains("#A2\n    ↳ sem transcrição"), "{t}");
        assert!(!log.lock().unwrap().iter().any(|l| l.starts_with("POST")), "sem transcrever=true não gasta Groq");
        let r = call(&c, "ler_mensagens", json!({ "jid": JID, "transcrever": true }));
        assert!(r["content"][0]["text"].as_str().unwrap().contains("#A2\n    ↳ transcrição: às oito"));
    }

    #[test]
    fn formato_das_mensagens() {
        let chat = json!({ "name": "Ana", "isGroup": false });
        let m = json!({ "id": "A1", "at": 1_796_553_000_000_i64, "fromMe": false, "text": "oi", "media": { "type": "audio", "seconds": 75 }, "quoted": { "id": "Q", "text": "antes" } });
        assert_eq!(format_message(&m, Some(&chat)), "[06/12 07:30] Ana: oi {audio 1:15} (respondendo: \"antes\" #Q)  #A1");
    }
}
