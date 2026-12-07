//! Servidor MCP (stdio) do WhatsApp Inbox para o Claude Code, porte de `server/mcp.ts`, `server/inbox-client.ts` e
//! `server/mcp-main.ts`. Só leitura e organização; a resposta ao cliente vira um rascunho pendente que a pessoa
//! envia, edita ou descarta na interface. O protocolo é JSON-RPC em linhas, por stdin/stdout: stdout é só do
//! protocolo (nada de `println!` solto), e os erros voltam ao Claude como `isError`.
//! Processo próprio e síncrono (sem tokio): fala com o app pela API HTTP local com o token do `mcp.json`.

use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde_json::{Map, Value, json};

use crate::mcp::{default_file, read_file};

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

pub struct Client {
    file: PathBuf,
    agent: ureq::Agent,
}

impl Client {
    pub fn new(file: PathBuf) -> Self {
        Self { file, agent: ureq::Agent::config_builder().http_status_as_error(false).build().into() }
    }

    fn chat_path(jid: &str) -> String {
        format!("/api/chats/{}", encode(jid))
    }

    /// Relê o arquivo a cada chamada: o app pode ter reiniciado com porta e token novos.
    fn raw(&self, method: &str, path: &str, body: Option<&Value>) -> Result<ureq::http::Response<ureq::Body>, String> {
        let info = read_file(&self.file).ok_or(INBOX_UNAVAILABLE)?;
        let url = format!("http://127.0.0.1:{}{path}", info.port);
        let sent = match (method, body) {
            ("GET", _) => self.agent.get(&url).header("x-inbox-token", &info.token).call(),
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
}

/// `encodeURIComponent`.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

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

fn slice16(s: &str, n: usize) -> String {
    if s.encode_utf16().count() <= n {
        return s.to_string();
    }
    String::from_utf16_lossy(&s.encode_utf16().take(n).collect::<Vec<_>>())
}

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
        t("listar_conversas", "Listar conversas", "Lista conversas do WhatsApp Inbox, da mais recente para a mais antiga. Filtra por status (aberta, aguardando, resolvida), etiqueta ou só não lidas.", schema(json!({
            "status": { "type": "string", "enum": STATUSES, "description": "Só conversas neste status." },
            "etiqueta": { "type": "string", "description": "Só conversas com esta etiqueta (principal ou extra)." },
            "soNaoLidas": { "type": "boolean", "description": "Só conversas com mensagem não lida." },
            "limite": { "type": "integer", "minimum": 1, "maximum": 200, "default": 30 },
        }), &["limite"])),
        t("ler_mensagens", "Ler mensagens", "Mensagens de uma conversa em ordem cronológica. Cada linha termina com #id, usado para citar em propor_resposta ou abrir mídia em ler_midia. Resposta a outra mensagem traz \"(respondendo: \"...\" #id)\" com o id da citada, que também abre em ler_midia.", schema(json!({
            "jid": { "type": "string", "description": "JID da conversa (de listar_conversas)." },
            "antes": { "type": "integer", "exclusiveMinimum": 0, "description": "Só mensagens anteriores a este instante (ms desde 1970), para paginar." },
            "limite": { "type": "integer", "minimum": 1, "maximum": 500, "default": 80 },
        }), &["jid", "limite"])),
        t("buscar_mensagens", "Buscar mensagens", "Busca um texto em todas as conversas. O trecho encontrado vem entre **.", schema(json!({ "texto": { "type": "string", "minLength": 1, "maxLength": 200 } }), &["texto"])),
        t("ler_midia", "Ler mídia", "Abre a mídia de uma mensagem: áudio vira transcrição (usa a transcrição salva; sem ela, transcreve agora pelo Groq, com custo), imagem vem como imagem, os demais são salvos em uma pasta temporária e devolvem o caminho.", schema(json!({
            "jid": { "type": "string" },
            "id": { "type": "string", "description": "id da mensagem (o #id de ler_mensagens)." },
        }), &["jid", "id"])),
        t("listar_etiquetas", "Listar etiquetas", "Etiquetas disponíveis para classificar conversas, com descrição.", schema(json!({}), &[])),
        t("perfil_contato", "Perfil do contato", "Dados da conversa (nome, telefone, nota interna, status) e o perfil no WhatsApp (recado, participantes de grupo).", schema(json!({ "jid": { "type": "string" } }), &["jid"])),
        t("marcar_lida", "Marcar como lida", "Marca a conversa como lida (também manda o recibo de leitura ao WhatsApp).", schema(json!({ "jid": { "type": "string" } }), &["jid"])),
        t("atualizar_conversa", "Atualizar conversa", "Muda status, etiqueta principal ou nota interna da conversa. Etiqueta precisa existir em listar_etiquetas; null remove.", schema(json!({
            "jid": { "type": "string" },
            "status": { "type": "string", "enum": STATUSES },
            "etiqueta": { "anyOf": [{ "type": "string" }, { "type": "null" }] },
            "nota": { "anyOf": [{ "type": "string", "maxLength": 5000 }, { "type": "null" }] },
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
    ]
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
    if let Some(f) = v.as_f64().filter(|_| ty == "integer") {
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
            Ok(text(header + &messages.iter().map(|m| format_message(m, chat.as_ref())).collect::<Vec<_>>().join("\n")))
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
            for (arg, field) in [("status", "status"), ("etiqueta", "label"), ("nota", "note")] {
                if let Some(v) = a.get(arg) {
                    patch.insert(field.into(), v.clone());
                }
            }
            if patch.is_empty() {
                return Ok(fail("Informe status, etiqueta ou nota."));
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
        _ => Err(format!("Tool {name} not found")),
    }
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
                Ok(args) => run_tool(client, name, &args).unwrap_or_else(fail),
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
    let client = Client::new(default_file());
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
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 12);
        let bad = handle(&c, &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"buscar_mensagens","arguments":{"texto":""}}})).unwrap();
        assert_eq!(bad["result"]["isError"], true);
        assert!(bad["result"]["content"][0]["text"].as_str().unwrap().contains("Too small"));
        // Sem o app aberto, cada ferramenta avisa.
        let off = handle(&c, &json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"listar_etiquetas","arguments":{}}})).unwrap();
        assert_eq!(off["result"]["content"][0]["text"], format!("Erro: {INBOX_UNAVAILABLE}"));
        assert_eq!(handle(&c, &json!({"jsonrpc":"2.0","id":5,"method":"x"})).unwrap()["error"]["code"], -32601);
    }

    #[test]
    fn formato_das_mensagens() {
        let chat = json!({ "name": "Ana", "isGroup": false });
        let m = json!({ "id": "A1", "at": 1_796_553_000_000_i64, "fromMe": false, "text": "oi", "media": { "type": "audio", "seconds": 75 }, "quoted": { "id": "Q", "text": "antes" } });
        assert_eq!(format_message(&m, Some(&chat)), "[06/12 07:30] Ana: oi {audio 1:15} (respondendo: \"antes\" #Q)  #A1");
    }
}
