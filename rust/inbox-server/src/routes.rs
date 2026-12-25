//! Todas as rotas da API em um despachante só, na mesma ordem de verificação do `createHandler`
//! de `server/http.ts` (a primeira que casa responde; as que não casam caem em 404).
//! Rotas de IA, MCP e transcrição vão para `ai::handle`.

use std::collections::HashMap;
use std::sync::OnceLock;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use inbox_core::inputs::{MediaFilter, MediaGroup, PendingDraftIn, PendingDraftMedia};
use inbox_core::js::{js_trim, now_ms};
use inbox_core::wa::{OutgoingFile, Place, TypingState};
use regex::Regex;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_stream::wrappers::ReceiverStream;

use crate::actions::{self, R, connected, on_chat_changed, plain};
use crate::ai::AiCall;
use crate::app::Shared;
use crate::export::{content_disposition, encode_uri_component};
use crate::http::{ApiResult, HttpError, json, json_status, raw_json};
use crate::media::{album_kind, download_name, opens_inline, served_type};
use crate::schemas as sc;

/// Limite de anexo enviado pelo app (o JSON leva base64, ~33% maior).
const MAX_MEDIA: usize = 100 * 1024 * 1024;
const MAX_MEDIA_TEXT: &str = "Arquivo maior que 100 MB.";
const MAX_ALBUM: usize = 32;

fn json_limit(bytes: usize) -> usize {
    (bytes * 4).div_ceil(3) + 64 * 1024
}

pub struct Ctx {
    pub app: Shared,
    pub method: Method,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: HeaderMap,
    /// Em `Mutex` só para o `Ctx` ser `Sync` (o corpo do axum não é) e poder ser emprestado entre `await`s.
    pub body: std::sync::Mutex<Body>,
}

impl Ctx {
    fn q(&self, key: &str) -> Option<&str> {
        self.query.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    fn has(&self, key: &str) -> bool {
        self.query.iter().any(|(k, _)| k == key)
    }
    /// `readJson`: corpo vazio vale `{}`.
    async fn read(&mut self, limit: usize) -> R<Value> {
        let bytes = axum::body::to_bytes(std::mem::take(self.body.get_mut().unwrap_or_else(|e| e.into_inner())), limit).await.map_err(|_| HttpError::new(413, "Conteúdo grande demais."))?;
        if bytes.is_empty() {
            return Ok(json!({}));
        }
        serde_json::from_str(&String::from_utf8_lossy(&bytes)).map_err(|_| HttpError::new(400, "JSON inválido."))
    }
    pub(crate) async fn body(&mut self) -> R<Value> {
        self.read(64 * 1024).await
    }
}

// ---- utilidades no jeito do JavaScript

/// `Number(texto)`: espaços nas pontas, vazio = 0, prefixos 0x/0o/0b; inválido = NaN.
fn js_num(s: &str) -> f64 {
    let t = js_trim(s);
    if t.is_empty() {
        return 0.0;
    }
    let radix = |p: &str, r: u32| u64::from_str_radix(&t[p.len()..], r).map(|v| v as f64).unwrap_or(f64::NAN);
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("0x") {
        return radix("0x", 16);
    }
    if lower.starts_with("0o") {
        return radix("0o", 8);
    }
    if lower.starts_with("0b") {
        return radix("0b", 2);
    }
    let (sign, rest) = match t.strip_prefix('-') {
        Some(r) => (-1.0, r),
        None => (1.0, t.strip_prefix('+').unwrap_or(t)),
    };
    if rest == "Infinity" {
        return sign * f64::INFINITY;
    }
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-')) {
        return f64::NAN;
    }
    rest.parse::<f64>().map(|v| sign * v).unwrap_or(f64::NAN)
}

/// `Number(x) || fallback` (zero e NaN caem no padrão).
fn num_or(s: Option<&str>, fallback: f64) -> f64 {
    let n = s.map(js_num).unwrap_or(0.0);
    if n == 0.0 || n.is_nan() { fallback } else { n }
}

/// `slice(0, n)` em unidades UTF-16.
use inbox_core::js::slice_utf16_lossy as slice16;

/// `decodeURIComponent`: sequência malformada vira o 500 "URI malformed" do Node.
fn decode(s: &str) -> R<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
            let Some(v) = hex else { return Err(plain("URI malformed")) };
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| plain("URI malformed"))
}

fn re(cell: &'static OnceLock<Regex>, pat: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pat).unwrap())
}

fn is_jid(s: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, sc::JID_RE).is_match(s)
}

/// Anexo vindo da tela, com a prévia de foto/vídeo quando veio; miniatura ilegível é ignorada.
fn outgoing_file(f: sc::FileIn) -> R<OutgoingFile> {
    Ok(OutgoingFile {
        body: base64_body(&f.data)?,
        mimetype: f.mimetype,
        file_name: f.file_name,
        caption: f.caption,
        seconds: f.seconds.map(|x| x.round() as u32),
        width: f.width,
        height: f.height,
        thumbnail: f.thumbnail.map(|t| sc::base64_lenient(&t)).filter(|b| !b.is_empty()),
        ..Default::default()
    })
}

fn base64_body(data: &str) -> R<Vec<u8>> {
    let body = sc::base64_lenient(data);
    if body.is_empty() {
        return Err(HttpError::new(400, "Arquivo vazio."));
    }
    if body.len() > MAX_MEDIA {
        return Err(HttpError::new(413, MAX_MEDIA_TEXT));
    }
    Ok(body)
}

fn empty(status: u16) -> Response {
    let mut res = Response::new(Body::empty());
    *res.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
    res
}

fn header(res: &mut Response, name: header::HeaderName, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        res.headers_mut().insert(name, v);
    }
}

async fn blk<T: Send + 'static>(app: &Shared, f: impl FnOnce(&inbox_core::Store) -> anyhow::Result<T> + Send + 'static) -> R<T> {
    let store = app.store.clone();
    Ok(tokio::task::spawn_blocking(move || f(&store)).await.map_err(anyhow::Error::from)??)
}

fn chat_json(app: &Shared, jid: &str) -> ApiResult {
    json(&app.store.get_chat(jid)?)
}

/// `onChatChanged(jid)` seguido da resposta com a conversa: uma leitura só para o evento e a resposta.
fn changed_chat_json(app: &Shared, jid: &str) -> ApiResult {
    let chat = app.store.get_chat(jid)?;
    app.broadcast("chat", &chat);
    json(&chat)
}

fn message_json(app: &Shared, jid: &str, id: &str) -> ApiResult {
    json(&app.store.get_message(jid, id)?)
}

fn ai_call(name: &'static str, jid: Option<&str>, id: Option<&str>, body: Value, ctx: &Ctx) -> AiCall {
    AiCall { name, jid: jid.map(String::from), id: id.map(String::from), body, query: ctx.query.iter().cloned().collect::<HashMap<_, _>>() }
}

async fn ai(ctx: &Ctx, name: &'static str, jid: Option<&str>, id: Option<&str>, body: Value) -> ApiResult {
    crate::ai::handle(&ctx.app, ai_call(name, jid, id, body, ctx)).await
}

pub fn no_chat() -> HttpError {
    HttpError::new(404, "Conversa não encontrada.")
}

fn state_json(app: &Shared) -> ApiResult {
    json(&app.public_state())
}

// ---- despacho

pub async fn handle(ctx: &mut Ctx) -> ApiResult {
    let app = ctx.app.clone();
    let method = ctx.method.as_str().to_string();
    let path = ctx.path.clone();
    let segs: Vec<&str> = path.strip_prefix('/').map(|p| p.split('/').collect()).unwrap_or_default();
    let m = method.as_str();
    let get = m == "GET";
    let post = m == "POST";

    // `^/api/chats/([^/]+)(/[a-z-]+)?$`
    static ACTION: OnceLock<Regex> = OnceLock::new();
    let chat_match: Option<(&str, String)> = match segs.as_slice() {
        ["api", "chats", x] if !x.is_empty() => Some((x, String::new())),
        ["api", "chats", x, a] if !x.is_empty() && re(&ACTION, r"^[a-z-]+$").is_match(a) => Some((x, format!("/{a}"))),
        ["api", "chats", x, "invite-link", "reset"] if !x.is_empty() => Some((x, "/invite-link/reset".to_string())),
        _ => None,
    };
    let jid: Option<String> = match &chat_match {
        Some((x, _)) => Some(decode(x)?),
        None => None,
    };
    let action = chat_match.as_ref().map(|(_, a)| a.clone()).unwrap_or_default();

    if path == "/api/events" && get {
        return Ok(crate::http::events(&app, ctx.q("only") == Some("lock"), ctx.from_mcp()));
    }
    // Conversa trancada não existe para quem não pode vê-la. Todo caminho com o jid passa por aqui; as rotas que o
    // recebem no corpo conferem `hides` cada uma.
    if let ["api", kind @ ("chats" | "media" | "transcribe" | "translations" | "chat-language" | "profile" | "photo" | "contacts"), x, ..] = segs.as_slice() {
        let target = decode(x)?;
        // Nestas, a conversa que não existe responde como a trancada também para a tela, antes de baixar ou perguntar qualquer coisa ao WhatsApp.
        let needs_chat = matches!(*kind, "media" | "transcribe" | "translations" | "chat-language");
        // A foto trancada responde como a de quem não tem foto, na própria rota; `contacts/check` não leva jid.
        if *kind != "photo" && path != "/api/contacts/check" && (ctx.missing(&target)? || (needs_chat && !app.store.has_chat(&target)?)) {
            return Err(no_chat());
        }
    }
    if let ["api", "locked", rest @ ..] = segs.as_slice() {
        if rest.len() <= 1 {
            return crate::chat_lock::handle(ctx, rest.first().unwrap_or(&"")).await;
        }
    }
    if path == "/api/lock" && get {
        return json(&app.lock.status());
    }
    if let (["api", "lock", action], true) = (segs.as_slice(), post) {
        return crate::lock::act(ctx, action).await;
    }
    if path == "/api/calls" && get {
        return json(&crate::calls::info(ctx));
    }
    if path == "/api/calls/cameras" && get {
        return crate::camera::list(&app, &ctx.headers).await;
    }
    if path == "/api/calls/history" && get {
        let missed = ctx.q("missed") == Some("1");
        let before = match ctx.q("before") {
            Some(c) => Some(inbox_core::store::call_cursor(c).ok_or_else(|| HttpError::new(400, "Cursor inválido."))?),
            None => None,
        };
        return json(&blk(&app, move |s| s.list_calls(missed, before, crate::calls::HISTORY_PAGE)).await?);
    }
    if path == "/api/calls/device" && post {
        return crate::calls::device(ctx).await;
    }
    if let ["api", "calls", id, verb] = segs.as_slice() {
        if post && !id.is_empty() {
            if let Some(res) = crate::calls::act(ctx, &decode(id)?, verb).await {
                return res;
            }
        }
    }
    if path == "/api/state" && get {
        return state_json(&app);
    }
    if path == "/api/chats" && get {
        return raw_json(blk(&app, |s| s.list_chats_json(5000)).await?);
    }
    if path == "/api/link-preview" && get {
        let target = ctx.q("url").unwrap_or("").to_string();
        static HTTP: OnceLock<Regex> = OnceLock::new();
        if !re(&HTTP, r"(?i)^https?://").is_match(&target) || target.encode_utf16().count() > 2048 {
            return Err(HttpError::new(400, "Link inválido."));
        }
        let out = tokio::task::spawn_blocking(move || crate::link_preview::fetch_preview(&target)).await.map_err(anyhow::Error::from)??;
        return json(&out);
    }
    if path == "/api/search" && get {
        let q = slice16(ctx.q("q").unwrap_or(""), 200);
        return raw_json(blk(&app, move |s| s.cached_json(format!("search\u{1}{q}"), |s| s.search(&q, 50))).await?);
    }
    if path == "/api/starred" && get {
        return json(&blk(&app, |s| s.list_starred(300)).await?);
    }
    if path == "/api/stickers" && get {
        return json(&blk(&app, |s| s.list_stickers(40)).await?);
    }
    if path == "/api/open-chat" && post {
        let v = ctx.body().await?;
        let asked = sc::open_chat(&v)?;
        if ctx.from_mcp() && matches!(asked, sc::OpenChat::Jid(_)) {
            return Err(HttpError::new(400, "Informe o telefone."));
        }
        let target = actions::open_target(&app, asked).await?;
        if ctx.hides(&target)? {
            return Err(actions::no_whatsapp());
        }
        return json(&actions::show_chat(&app, &target)?);
    }
    if path == "/api/contacts" && get {
        return json(&blk(&app, |s| s.list_contacts()).await?);
    }
    if path == "/api/contacts" && post {
        let v = ctx.body().await?;
        let c = sc::contact(&v)?;
        return json(&actions::save_contact(ctx, &c.phone, &c.first_name, c.last_name.as_deref()).await?);
    }
    if path == "/api/contacts/check" && get {
        let phone = ctx.q("phone").map(|p| js_trim(p).to_string()).unwrap_or_default();
        if phone.is_empty() {
            return Err(HttpError::new(400, "Informe o número."));
        }
        return json(&actions::check_contact(ctx, &phone).await?);
    }
    if let ["api", "contacts", x] = segs.as_slice() {
        if !x.is_empty() && m == "DELETE" {
            let target = decode(x)?;
            static CONTACT: OnceLock<Regex> = OnceLock::new();
            if !re(&CONTACT, r"^[0-9]+@s\.whatsapp\.net$").is_match(&target) {
                return Err(HttpError::new(400, "Contato inválido."));
            }
            actions::delete_contact(&app, &target).await?;
            return Ok(empty(204));
        }
    }
    if path == "/api/groups" && post {
        let v = ctx.body().await?;
        let (subject, participants) = sc::group_create(&v)?;
        connected(&app)?;
        let jid = app.wa.create_group(&subject, &participants).await?;
        return Ok(json_status(StatusCode::CREATED, &actions::show_chat(&app, &jid)?));
    }

    // Rascunho pendente: sub-rotas com dois segmentos.
    if let ["api", "chats", x, "pending-draft", which @ ("media" | "send")] = segs.as_slice() {
        if !x.is_empty() {
            let draft_jid = decode(x)?;
            if !app.store.has_chat(&draft_jid)? {
                return Err(no_chat());
            }
            let Some(draft) = app.store.get_pending_draft(&draft_jid)? else {
                return Err(HttpError::new(404, "Não há rascunho pendente nesta conversa."));
            };
            if *which == "media" && get {
                let Some(media) = draft.media else { return Err(HttpError::new(404, "O rascunho não tem anexo.")) };
                let mut res = Response::new(Body::from(media.body.clone()));
                let served = served_type(&media.mimetype, Some(&media.file_name));
                file_headers(&mut res, &served, &download_name(&media.mimetype, Some(&media.file_name)), false);
                header(&mut res, header::CONTENT_LENGTH, &media.body.len().to_string());
                header(&mut res, header::CACHE_CONTROL, "no-store");
                return Ok(res);
            }
            if *which == "send" && post {
                ctx.body().await?;
                let quoted_id = draft.quoted_id.clone();
                if let Some(q) = &quoted_id {
                    if app.store.message_key(&draft_jid, q)?.is_none() {
                        return Err(HttpError::new(404, "A mensagem respondida não está mais salva."));
                    }
                }
                // Só limpa depois do envio dar certo: em falha o rascunho continua para tentar de novo.
                if let Some(media) = draft.media {
                    let file = OutgoingFile { body: media.body, mimetype: media.mimetype, file_name: media.file_name, caption: (!draft.text.is_empty()).then(|| draft.text.clone()), ..Default::default() };
                    actions::send_media(&app, &draft_jid, file, quoted_id.as_deref(), None).await?;
                } else {
                    actions::send_text(&app, &draft_jid, &draft.text, quoted_id.as_deref(), None, Vec::new(), false, None).await?;
                }
                app.store.clear_pending_draft(&draft_jid)?;
                return changed_chat_json(&app, &draft_jid);
            }
        }
    }

    if let Some(jid) = &jid {
        if !app.store.has_chat(jid)? {
            return Err(no_chat());
        }
        if let Some(res) = chat_route(ctx, jid, &action).await? {
            return Ok(res);
        }
    }

    // /api/(profile|photo)/:jid
    if let ["api", kind @ ("profile" | "photo"), x] = segs.as_slice() {
        if !x.is_empty() && get {
            let target = decode(x)?;
            if !is_jid(&target) {
                return Err(HttpError::new(400, "Contato inválido."));
            }
            if *kind == "profile" {
                connected(&app)?;
                return json(&app.wa.profile(&target).await?);
            }
            let missing = ctx.missing(&target)?;
            // Trancada vista com a pasta aberta fica fora do cache do navegador, que a entregaria depois de fechada.
            let cache = if !missing && app.store.is_locked(&target)? { "no-store" } else { "private, max-age=3600" };
            let bytes = if missing {
                None
            } else if ctx.has("full") {
                app.photos.full(&target).await
            } else {
                app.photos.thumb(&target).await
            };
            let Some(bytes) = bytes else {
                // Sem foto: a tela mostra as iniciais. Cache curto para não perguntar a cada rolagem.
                let mut res = empty(404);
                header(&mut res, header::CACHE_CONTROL, cache);
                return Ok(res);
            };
            let mut res = Response::new(Body::from(Bytes::from(bytes.as_ref().clone())));
            header(&mut res, header::CONTENT_TYPE, "image/jpeg");
            header(&mut res, header::CACHE_CONTROL, cache);
            header(&mut res, header::CONTENT_LENGTH, &bytes.len().to_string());
            return Ok(res);
        }
    }

    // MCP, IA e transcrição
    if path == "/api/mcp/status" && get {
        return ai(ctx, "mcp.status", None, None, Value::Null).await;
    }
    if (path == "/api/mcp/register" || path == "/api/mcp/unregister") && post {
        let v = ctx.body().await?;
        return ai(ctx, if path.ends_with("/register") { "mcp.register" } else { "mcp.unregister" }, None, None, v).await;
    }
    if path == "/api/ai" && get {
        return ai(ctx, "ai.status", None, None, Value::Null).await;
    }
    if path == "/api/ai/usage" && get {
        let days = ctx.q("days");
        let provider = ctx.q("provider").filter(|p| matches!(*p, "jev" | "deepseek" | "local" | "claude")).map(String::from);
        let since = match days {
            None | Some("all") => None,
            Some(d) => Some(now_ms() - (num_or(Some(d), 30.0).clamp(1.0, 3650.0) * 86_400_000.0) as i64),
        };
        let rate = {
            let n = app.store.get_setting("usd_brl")?.map(|s| js_num(&s)).unwrap_or(0.0);
            if n == 0.0 || n.is_nan() { 5.5 } else { n }
        };
        return json(&blk(&app, move |s| s.ai_usage_summary(since, rate, provider.as_deref())).await?);
    }
    if path == "/api/ai/usage/rate" && m == "PUT" {
        let v = ctx.body().await?;
        let rate = sc::usage_rate(&v)?;
        app.store.set_setting("usd_brl", rate.map(|r| r.to_string()).as_deref())?;
        return json(&json!({ "ok": true }));
    }
    if m == "PUT" {
        let name = match path.as_str() {
            "/api/ai/provider" => Some("ai.provider"),
            "/api/ai/deepseek-model" => Some("ai.deepseek-model"),
            "/api/ai/claude-model" => Some("ai.claude-model"),
            "/api/ai/summary-model" => Some("ai.summary-model"),
            "/api/ai/claude-options" => Some("ai.claude-options"),
            "/api/ai/jev-context" => Some("ai.jev-context"),
            "/api/ai/deepseek-options" => Some("ai.deepseek-options"),
            "/api/ai/instructions" => Some("ai.instructions"),
            _ => None,
        };
        if let Some(name) = name {
            let v = ctx.body().await?;
            return ai(ctx, name, None, None, v).await;
        }
    }
    if path == "/api/transcribe-recording" && post {
        let v = ctx.read((25usize * 1024 * 1024 * 4).div_ceil(3) + 1024).await?;
        sc::transcribe_recording(&v)?;
        return ai(ctx, "transcribe.recording", None, None, v).await;
    }
    // Tradução: cache da conversa, idioma do contato, botão "Traduzir" e texto do campo de mensagem.
    if let ["api", "translations", a] = segs.as_slice()
        && !a.is_empty()
        && get
    {
        return ai(ctx, "translations.get", Some(&decode(a)?), None, Value::Null).await;
    }
    if let ["api", "translations", a, b] = segs.as_slice()
        && !a.is_empty()
        && !b.is_empty()
        && post
    {
        return ai(ctx, "translations.run", Some(&decode(a)?), Some(&decode(b)?), Value::Null).await;
    }
    if let ["api", "chat-language", a] = segs.as_slice()
        && !a.is_empty()
        && get
    {
        return ai(ctx, "chat-language", Some(&decode(a)?), None, Value::Null).await;
    }
    if path == "/api/translate" && post {
        let v = ctx.body().await?;
        if let Some(jid) = v["jid"].as_str()
            && ctx.missing(jid)?
        {
            return Err(no_chat());
        }
        return ai(ctx, "translate", None, None, v).await;
    }
    if let ["api", "transcribe", a, b, "summary"] = segs.as_slice() {
        if !a.is_empty() && !b.is_empty() && post {
            let v = ctx.body().await?;
            return ai(ctx, "transcribe.summary", Some(&decode(a)?), Some(&decode(b)?), v).await;
        }
    }
    if let ["api", "transcribe", a, b] = segs.as_slice() {
        if !a.is_empty() && !b.is_empty() && get {
            return ai(ctx, "transcribe.get", Some(&decode(a)?), Some(&decode(b)?), Value::Null).await;
        }
        if !a.is_empty() && !b.is_empty() && post {
            let v = ctx.body().await?;
            return ai(ctx, "transcribe.run", Some(&decode(a)?), Some(&decode(b)?), v).await;
        }
    }

    // /api/media/:jid/:id[/nome]
    if let ["api", "media", a, b, rest @ ..] = segs.as_slice() {
        if get && !a.is_empty() && !b.is_empty() && rest.len() <= 1 && rest.iter().all(|r| !r.is_empty()) {
            return media(ctx, &decode(a)?, &decode(b)?).await;
        }
    }

    if let ["api", "reminders", n, rest @ ..] = segs.as_slice() {
        let done = rest == ["done"];
        if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && (rest.is_empty() || done) && ((done && post) || (!done && m == "DELETE")) {
            ctx.body().await?;
            let id = n.parse::<i64>().unwrap_or(i64::MAX);
            let hidden = match app.store.reminder_chat(id)? {
                Some(jid) => ctx.hides(&jid)?,
                None => false,
            };
            if hidden {
                return Err(HttpError::new(404, "Lembrete não encontrado."));
            }
            let Some(chat_jid) = app.store.finish_reminder(id, if done { "done" } else { "delete" }, None)? else {
                return Err(HttpError::new(404, "Lembrete não encontrado."));
            };
            return changed_chat_json(&app, &chat_jid);
        }
    }
    if path == "/api/quick-replies" && get {
        return json(&app.store.list_quick_replies()?);
    }
    if path == "/api/quick-replies" && m == "PUT" {
        let v = ctx.body().await?;
        return json(&app.store.save_quick_replies(&sc::quick_replies(&v)?)?);
    }
    if path == "/api/quick-replies/import" && post {
        ctx.body().await?;
        connected(&app)?;
        let imported = app.wa.business_quick_replies().await?;
        let (list, added, updated) = actions::merge_quick_replies(&app.store.list_quick_replies()?, &imported);
        let saved = app.store.save_quick_replies(&list)?;
        return json(&json!({ "list": saved, "added": added, "updated": updated, "found": imported.len() }));
    }
    if path == "/api/labels/import" && post {
        ctx.body().await?;
        connected(&app)?;
        let found = app.wa.business_labels().await?.found;
        let result = app.store.import_wa_labels()?;
        on_chat_changed(&app, "*")?;
        return json(&json!({ "labels": app.store.list_labels()?, "found": found, "created": result.created, "skipped": result.skipped }));
    }
    if path == "/api/labels" && get {
        return json(&app.store.list_labels()?);
    }
    if path == "/api/labels" && m == "PUT" {
        let v = ctx.body().await?;
        let labels = app.store.save_labels(&sc::labels(&v)?)?;
        on_chat_changed(&app, "*")?;
        return json(&labels);
    }
    if path == "/api/settings" && m == "PUT" {
        let v = ctx.body().await?;
        actions::save_settings(&app, sc::settings(&v)?).await?;
        return state_json(&app);
    }
    if path == "/api/reconnect" && post {
        if app.wa.enabled() {
            app.wa.wake(Some("Reconectando a pedido."));
        }
        return state_json(&app);
    }
    if path == "/api/pair-code" {
        // A tela só oferece "conectar com número" se esta rota existir (no Node, 404).
        if get {
            return json(&json!({ "supported": app.wa.enabled() }));
        }
        if post {
            let v = ctx.body().await?;
            let phone = v.get("phone").and_then(Value::as_str).unwrap_or_default();
            return json(&crate::pair::request(app.wa.as_ref(), app.wa_disabled, phone).await?);
        }
        if m == "DELETE" {
            app.wa.cancel_pairing().await;
            return Ok(empty(204));
        }
    }
    if path == "/api/logout" && post {
        connected(&app)?;
        app.wa.logout().await?;
        return state_json(&app);
    }
    if path == "/api/reset" && post {
        let v = ctx.body().await?;
        actions::reset(&app, sc::reset_reconnect(&v)?).await?;
        return state_json(&app);
    }
    if path == "/api/send-log" && get {
        let mut lines = app.delivery.tail(200);
        if ctx.locked_hidden() {
            // A linha traz só o número da conversa, numa coluna própria.
            let locked: Vec<String> = app.store.locked_jids()?.iter().map(|jid| format!("  {}  ", jid.split('@').next().unwrap_or_default())).collect();
            lines.retain(|line| !locked.iter().any(|number| line.contains(number)));
        }
        return json(&json!({ "file": app.delivery.file.to_string_lossy(), "lines": lines }));
    }
    if path == "/api/backup" && get {
        let body = actions::backup(&app, ctx.locked_hidden()).await?;
        let stamp = chrono_day(now_ms());
        let mut res = Response::new(Body::from(body));
        header(&mut res, header::CONTENT_TYPE, "application/vnd.sqlite3");
        header(&mut res, header::CONTENT_DISPOSITION, &format!("attachment; filename=\"whatsapp-inbox-backup-{stamp}.db\""));
        header(&mut res, header::CACHE_CONTROL, "no-store");
        return Ok(res);
    }
    if path.starts_with("/api/") {
        return Err(HttpError::new(404, "Rota não encontrada."));
    }
    crate::http::static_file(&app, &ctx.method, &ctx.headers, &path).await
}

/// `AAAA-MM-DD` (UTC) de um instante em ms.
fn chrono_day(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(mo <= 2);
    format!("{y:04}-{mo:02}-{d:02}")
}

// ---- rotas de uma conversa (`if (jid)` do Node); None = não casou, segue o despacho

async fn chat_route(ctx: &mut Ctx, jid: &str, action: &str) -> R<Option<Response>> {
    let app = ctx.app.clone();
    let m = ctx.method.as_str().to_string();
    let m = m.as_str();
    let is_group = jid.ends_with("@g.us");
    let res: ApiResult = match (action, m) {
        ("/pending-draft", "PUT") => {
            let v = ctx.read(json_limit(MAX_MEDIA)).await?;
            let d = sc::pending_draft(&v)?;
            let text = js_trim(&d.text).to_string();
            if text.is_empty() && d.media.is_none() {
                return Err(HttpError::new(400, "Escreva um texto ou anexe um arquivo."));
            }
            if let Some(q) = &d.quoted_id {
                if app.store.message_key(jid, q)?.is_none() {
                    return Err(HttpError::new(404, "A mensagem respondida não está mais salva."));
                }
            }
            let media = match d.media {
                Some((file_name, mimetype, data)) => Some(PendingDraftMedia { body: base64_body(&data)?, mimetype, file_name }),
                None => None,
            };
            let chat = app.store.set_pending_draft(jid, &PendingDraftIn { text, quoted_id: d.quoted_id, media, source: d.source }, None)?;
            on_chat_changed(&app, jid)?;
            json(&chat)
        }
        ("/pending-draft", "GET") => {
            let Some(draft) = app.store.get_pending_draft(jid)? else {
                return Err(HttpError::new(404, "Não há rascunho pendente nesta conversa."));
            };
            let quoted = match &draft.quoted_id {
                Some(q) => app.store.get_message(jid, q)?,
                None => None,
            };
            json(&json!({
                "text": draft.text,
                "quotedId": draft.quoted_id,
                "quoted": quoted,
                "media": draft.media.as_ref().map(|m| json!({ "mimetype": m.mimetype, "fileName": m.file_name })),
                "source": draft.source,
                "createdAt": draft.created_at,
            }))
        }
        ("/pending-draft", "DELETE") => {
            app.store.clear_pending_draft(jid)?;
            changed_chat_json(&app, jid)
        }
        ("", "PATCH") => {
            let v = ctx.body().await?;
            let sc::PatchIn { mut patch, note } = sc::chat_patch(&v)?;
            let known: Vec<String> = app.store.list_labels()?.into_iter().map(|l| l.name).collect();
            if let Some(Some(l)) = &patch.label {
                if !known.contains(l) {
                    return Err(HttpError::new(400, "Etiqueta não cadastrada."));
                }
            }
            if patch.extra_labels.as_ref().is_some_and(|l| l.iter().any(|x| !known.contains(x))) {
                return Err(HttpError::new(400, "Etiqueta não cadastrada."));
            }
            if let Some(Some(until)) = patch.snoozed_until {
                if until <= now_ms() {
                    return Err(HttpError::new(400, "Escolha um horário no futuro para adiar."));
                }
            }
            // "Marcar como lida" zera as não lidas e manda os recibos, como abrir a conversa.
            if patch.marked_unread == Some(false) {
                actions::mark_read(&app, jid).await?;
            }
            let (archived, muted, pinned, unread) = (patch.archived, patch.muted_until, patch.pinned, patch.marked_unread);
            let labels_changed = patch.label.is_some() || patch.extra_labels.is_some();
            patch.marked_unread = (unread == Some(true)).then_some(true);
            let before = app.store.get_chat(jid)?;
            let after = app.store.update_chat(jid, &patch, None)?;
            if let (Some(b), Some(a), true) = (&before, &after, labels_changed) {
                let (add, remove) = actions::label_diff(&app, b, a)?;
                if !add.is_empty() || !remove.is_empty() {
                    actions::sync_labels(&app, jid, add, remove);
                }
            }
            if let Some(n) = &note {
                app.store.set_note(jid, n.as_deref())?;
            }
            if let Some(a) = archived {
                actions::sync_archive(&app, jid, a);
            }
            if let Some(until) = muted {
                actions::sync_mute(&app, jid, until);
            }
            if let Some(p) = pinned {
                actions::sync_pin(&app, jid, p);
            }
            if unread == Some(true) {
                actions::sync_unread(&app, jid, true);
            }
            changed_chat_json(&app, jid)
        }
        ("/search", "GET") => {
            let (jid, q) = (jid.to_string(), slice16(ctx.q("q").unwrap_or(""), 200));
            json(&blk(&app, move |s| s.search_in_chat(&jid, &q, 500)).await?)
        }
        ("/messages", "GET") => {
            if let Some(around) = ctx.q("around").filter(|a| !a.is_empty()).map(String::from) {
                let j = jid.to_string();
                let list = blk(&app, move |s| s.list_messages_around(&j, &around, 20, 1000)).await?;
                return match list {
                    Some(l) => Ok(Some(json(&l)?)),
                    None => Err(HttpError::new(404, "Mensagem não encontrada.")),
                };
            }
            let before = Some(num_or(ctx.q("before"), 0.0)).filter(|b| *b != 0.0).map(|b| b as i64);
            let limit = num_or(ctx.q("limit"), 80.0).clamp(1.0, 500.0) as i64;
            let key = format!("{jid}\u{1}{before:?}\u{1}{limit}");
            let j = jid.to_string();
            raw_json(blk(&app, move |s| s.cached_chat_json(&j, key, |s| s.list_messages(&j, before, limit))).await?)
        }
        // Histórico no celular: o pedido sai agora, as mensagens chegam depois pelo "reload".
        ("/history", "POST") => {
            ctx.body().await?;
            connected(&app)?;
            let requested = app.wa.fetch_older(jid, None).await.map_err(|e| HttpError::new(409, e.to_string()))?;
            if !requested {
                return Err(HttpError::new(409, "Ainda não há mensagem nesta conversa para buscar as anteriores."));
            }
            Ok(json_status(StatusCode::ACCEPTED, &json!({ "requested": true })))
        }
        ("/read", "POST") => {
            actions::mark_read(&app, jid).await?;
            chat_json(&app, jid)
        }
        ("/send-media", "POST") => {
            let v = ctx.read(json_limit(MAX_MEDIA)).await?;
            let s = sc::send_media(&v)?;
            let file = OutgoingFile {
                ptt: s.ptt.unwrap_or(false),
                sticker: s.sticker.unwrap_or(false),
                view_once: s.view_once.unwrap_or(false),
                waveform: s.waveform,
                ..outgoing_file(s.file)?
            };
            actions::send_media(&app, jid, file, s.quoted_id.as_deref(), None).await?;
            chat_json(&app, jid)
        }
        ("/album", "POST") => {
            let v = ctx.read(MAX_ALBUM * json_limit(MAX_MEDIA)).await?;
            let (files, quoted) = sc::album(&v)?;
            let mut decoded = Vec::with_capacity(files.len());
            for f in files {
                let file = outgoing_file(f)?;
                if album_kind(&file.mimetype).is_none() {
                    return Err(HttpError::new(400, "Álbum só leva fotos e vídeos."));
                }
                decoded.push(file);
            }
            actions::send_album(&app, jid, decoded, quoted.as_deref()).await?;
            chat_json(&app, jid)
        }
        ("/send-contacts", "POST") => {
            let v = ctx.body().await?;
            let cards = sc::send_contacts(&v)?;
            connected(&app)?;
            app.wa.send_contacts(jid, &cards).await?;
            chat_json(&app, jid)
        }
        ("/lock", "POST") => crate::chat_lock::set(ctx, jid).await,
        ("/call", "POST") => crate::calls::start(&app, jid).await,
        ("/send", "POST") => {
            let v = ctx.body().await?;
            let s = sc::send(&v)?;
            if let Some(q) = &s.quoted_id {
                if ctx.hides(s.quoted_chat.as_deref().unwrap_or(jid))? || app.store.message_key(s.quoted_chat.as_deref().unwrap_or(jid), q)?.is_none() {
                    return Err(HttpError::new(404, "A mensagem respondida não está mais salva."));
                }
            }
            actions::send_text(&app, jid, &s.text, s.quoted_id.as_deref(), s.quoted_chat.as_deref(), s.mentions, s.mention_all, s.id).await?;
            chat_json(&app, jid)
        }
        ("/poll", "POST") => {
            let v = ctx.body().await?;
            let p = sc::poll(&v)?;
            connected(&app)?;
            app.wa.send_poll(jid, &p.question, &p.options, p.multiple).await?;
            chat_json(&app, jid)
        }
        ("/vote", "POST") => {
            let v = ctx.body().await?;
            let (id, options) = sc::vote(&v)?;
            connected(&app)?;
            json(&app.wa.vote_poll(jid, &id, &options).await?)
        }
        ("/location", "POST") => {
            let v = ctx.body().await?;
            let l = sc::location(&v)?;
            connected(&app)?;
            app.wa.send_location(jid, Place { lat: l.lat, lng: l.lng, name: l.name, address: l.address }).await?;
            chat_json(&app, jid)
        }
        ("/sticker", "POST") => {
            let v = ctx.body().await?;
            let (from_chat, from_id) = sc::sticker(&v)?;
            if ctx.missing(&from_chat)? {
                return Err(no_chat());
            }
            actions::send_sticker(&app, jid, &from_chat, &from_id).await?;
            chat_json(&app, jid)
        }
        ("/star", "POST") => {
            let v = ctx.body().await?;
            let (id, starred) = sc::star(&v)?;
            if app.store.message_key(jid, &id)?.is_none() {
                return Err(HttpError::new(404, "Mensagem não encontrada."));
            }
            connected(&app)?;
            let synced = app.wa.star(jid, &id, starred).await?;
            json(&json!({ "message": app.store.get_message(jid, &id)?, "synced": synced }))
        }
        ("/pin", "POST") => {
            let v = ctx.body().await?;
            let (id, seconds) = sc::pin(&v)?;
            if app.store.message_key(jid, &id)?.is_none() {
                return Err(HttpError::new(404, "Mensagem não encontrada."));
            }
            connected(&app)?;
            app.wa.pin_message(jid, &id, seconds).await?;
            chat_json(&app, jid)
        }
        ("/ephemeral", "POST") => {
            let v = ctx.body().await?;
            let seconds = sc::ephemeral(&v)?;
            connected(&app)?;
            app.wa.set_ephemeral(jid, seconds).await?;
            chat_json(&app, jid)
        }
        ("/block", "POST") => {
            let v = ctx.body().await?;
            let blocked = sc::blocked(&v)?;
            connected(&app)?;
            app.wa.set_blocked(jid, blocked).await?;
            json(&json!({ "blocked": blocked }))
        }
        ("/leave", "POST") => {
            ctx.body().await?;
            if !is_group {
                return Err(HttpError::new(400, "Só dá para sair de grupos."));
            }
            connected(&app)?;
            app.wa.leave_group(jid).await?;
            app.broadcast("chat", &app.store.get_chat(jid)?);
            chat_json(&app, jid)
        }
        ("", "DELETE") => json(&actions::delete_chat(&app, jid).await?),
        ("/participants", "POST") => {
            let v = ctx.body().await?;
            let (act, participants) = sc::participants_update(&v)?;
            if !is_group {
                return Err(HttpError::new(400, "Só grupos têm participantes."));
            }
            connected(&app)?;
            json(&app.wa.update_participants(jid, &participants, act).await?)
        }
        ("/group-info", "POST") => {
            let v = ctx.body().await?;
            let info = sc::group_info(&v)?;
            if !is_group {
                return Err(HttpError::new(400, "Só grupos têm nome e descrição."));
            }
            connected(&app)?;
            app.wa.update_group_info(jid, info).await?;
            app.broadcast("chat", &app.store.get_chat(jid)?);
            chat_json(&app, jid)
        }
        ("/invite-link", "GET") | ("/invite-link/reset", "POST") => {
            let reset = m == "POST";
            if reset {
                ctx.body().await?;
            }
            if !is_group {
                return Err(HttpError::new(400, "Só grupos têm link de convite."));
            }
            connected(&app)?;
            json(&json!({ "link": app.wa.invite_link(jid, reset).await? }))
        }
        ("/group-settings", "POST") => {
            let v = ctx.body().await?;
            let settings = sc::group_settings(&v)?;
            if !is_group {
                return Err(HttpError::new(400, "Só grupos têm permissões."));
            }
            connected(&app)?;
            for setting in settings {
                app.wa.set_group_setting(jid, setting).await?;
            }
            json(&json!({ "ok": true }))
        }
        ("/info", "GET") => {
            let id = ctx.q("id").unwrap_or("").to_string();
            let Some(message) = app.store.get_message(jid, &id)? else { return Err(HttpError::new(404, "Mensagem não encontrada.")) };
            json(&json!({ "message": message, "receipts": app.store.message_receipts(jid, &id)? }))
        }
        ("/export", "GET") => {
            let file = actions::export_chat(&app, jid, ctx.q("media") == Some("1")).await?;
            let mut res = Response::new(Body::from(file.bytes.clone()));
            header(&mut res, header::CONTENT_TYPE, file.content_type);
            header(&mut res, header::CONTENT_LENGTH, &file.bytes.len().to_string());
            header(&mut res, header::CONTENT_DISPOSITION, &content_disposition(&file.file_name));
            header(&mut res, header::CACHE_CONTROL, "no-store");
            Ok(res)
        }
        ("/photo", "POST" | "DELETE") => {
            if !is_group {
                return Err(HttpError::new(400, "Só grupos têm foto editável aqui."));
            }
            if m == "DELETE" {
                connected(&app)?;
                app.wa.set_group_photo(jid, None).await?;
                app.broadcast("chat", &app.store.get_chat(jid)?);
                return Ok(Some(json(&json!({ "ok": true }))?));
            }
            let v = ctx.read(2 * 1024 * 1024).await?;
            let data = sc::photo_data(&v)?;
            let jpeg = sc::base64_lenient(&data);
            if jpeg.len() < 4 || jpeg[0] != 0xff || jpeg[1] != 0xd8 {
                return Err(HttpError::new(400, "A foto precisa ser um JPEG."));
            }
            if jpeg.len() > 1024 * 1024 {
                return Err(HttpError::new(400, "A foto precisa ter até 1 MB."));
            }
            connected(&app)?;
            app.wa.set_group_photo(jid, Some(jpeg)).await?;
            app.broadcast("chat", &app.store.get_chat(jid)?);
            json(&json!({ "ok": true }))
        }
        ("/accept-invite", "POST") => {
            let v = ctx.body().await?;
            let id = sc::id_field(&v)?;
            connected(&app)?;
            let target = app.wa.accept_invite(jid, &id).await?;
            if ctx.hides(&target)? {
                return Err(no_chat());
            }
            json(&actions::show_chat(&app, &target)?)
        }
        ("/delete", "POST") => {
            let v = ctx.body().await?;
            let (id, mode) = sc::delete(&v)?;
            if app.store.message_key(jid, &id)?.is_none() {
                return Err(HttpError::new(404, "Mensagem não encontrada."));
            }
            let synced = actions::delete_message(&app, jid, &id, &mode).await?;
            json(&json!({ "chat": app.store.get_chat(jid)?, "synced": synced }))
        }
        ("/participants", "GET") => {
            connected(&app)?;
            json(&app.wa.participants(jid).await?)
        }
        ("/edit", "POST") => {
            let v = ctx.body().await?;
            let (id, text) = sc::edit(&v)?;
            connected(&app)?;
            app.wa.edit_sent(jid, &id, &text).await?;
            message_json(&app, jid, &id)
        }
        ("/forward", "POST") => {
            let v = ctx.body().await?;
            let (id, to) = sc::forward(&v)?;
            if ctx.hides(&to)? || !app.store.has_chat(&to)? {
                return Err(HttpError::new(404, "Conversa de destino não encontrada."));
            }
            if app.store.get_message(jid, &id)?.is_none() {
                return Err(HttpError::new(404, "Mensagem não encontrada."));
            }
            actions::forward(&app, jid, &id, &to).await?;
            chat_json(&app, &to)
        }
        ("/watch", "POST") => {
            if app.wa.enabled() {
                app.wa.watch_presence(jid).await?;
            }
            json(&json!({ "ok": true }))
        }
        ("/typing", "POST") => {
            let v = ctx.body().await?;
            let state = sc::typing(&v)?;
            let send_typing = crate::prefs::read(&app.store).get("sendTyping").is_some_and(|v| v.as_bool().unwrap_or(false));
            if send_typing && app.wa.enabled() {
                app.wa.typing(jid, if state == "composing" { TypingState::Composing } else { TypingState::Paused }).await?;
            }
            json(&json!({ "ok": true }))
        }
        ("/react", "POST") => {
            let v = ctx.body().await?;
            let (id, emoji) = sc::react(&v)?;
            connected(&app)?;
            app.wa.react(jid, &id, &emoji).await?;
            message_json(&app, jid, &id)
        }
        ("/reminders", "GET") => json(&app.store.list_reminders(jid)?),
        ("/reminders", "POST") => {
            let v = ctx.body().await?;
            let r = sc::reminder(&v)?;
            let reminder = app.store.add_reminder(jid, r.due_at, &r.text, None)?;
            on_chat_changed(&app, jid)?;
            Ok(json_status(StatusCode::CREATED, &reminder))
        }
        ("/draft", "POST") => {
            let v = ctx.body().await?;
            ai(ctx, "chat.draft", Some(jid), None, v).await
        }
        ("/voucher", "POST") => {
            let v = ctx.body().await?;
            let (legenda, voucher) = sc::voucher_body(&v)?;
            json(&actions::propose_voucher(&app, jid, js_trim(&legenda).to_string(), voucher).await?)
        }
        ("/summary", "POST") => {
            let v = ctx.body().await?;
            ai(ctx, "chat.summary", Some(jid), None, v).await
        }
        ("/media", "GET") => {
            let group = match ctx.q("type") {
                Some("docs") => MediaGroup::Docs,
                Some("links") => MediaGroup::Links,
                _ => MediaGroup::Visual,
            };
            let before = Some(num_or(ctx.q("before"), 0.0)).filter(|b| *b != 0.0).map(|b| b as i64);
            let from = ctx.q("from").filter(|f| *f == "me" || *f == "them").map(String::from);
            let q = ctx.q("q").map(|q| slice16(q, 100));
            let j = jid.to_string();
            json(&blk(&app, move |s| s.list_media(&j, group, before, &MediaFilter { q, from }, 60)).await?)
        }
        ("/persona", "GET") => ai(ctx, "chat.persona.get", Some(jid), None, Value::Null).await,
        ("/persona", "POST") => {
            let v = ctx.body().await?;
            ai(ctx, "chat.persona.refresh", Some(jid), None, v).await
        }
        ("/classify", "POST") => {
            let v = ctx.body().await?;
            ai(ctx, "chat.classify", Some(jid), None, v).await
        }
        _ => return Ok(None),
    };
    Ok(Some(res?))
}

// ---- mídia com Range

/// Cabeçalhos de um arquivo que veio de fora (anexo recebido, anexo de rascunho): o que o navegador abriria
/// como página sai como download. `sandbox` é a segunda barreira: aberto mesmo assim, não roda script. O PDF
/// fica sem ela porque o visualizador do Chromium não abre em página isolada.
fn file_headers(res: &mut Response, served: &str, name: &str, download: bool) {
    let inline = opens_inline(served);
    header(res, header::CONTENT_TYPE, served);
    header(res, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if served != "application/pdf" {
        header(res, header::CONTENT_SECURITY_POLICY, "sandbox");
    }
    let how = if download || !inline { "attachment" } else { "inline" };
    header(res, header::CONTENT_DISPOSITION, &format!("{how}; filename*=UTF-8''{}", encode_uri_component(name)));
}

async fn media(ctx: &Ctx, jid: &str, id: &str) -> ApiResult {
    let file = actions::read_media(&ctx.app, jid, id, true)
        .await
        .map_err(|e| HttpError::new(502, format!("Não foi possível baixar a mídia. Ela pode ter expirado no WhatsApp. ({e})")))?;
    let size = tokio::fs::metadata(&file.file).await.map_err(anyhow::Error::from)?.len();
    let served = served_type(&file.mimetype, file.file_name.as_deref());
    let locked = ctx.app.store.is_locked(jid)?;
    let base = |res: &mut Response| {
        file_headers(res, &served, &download_name(&file.mimetype, file.file_name.as_deref()), ctx.has("download"));
        // Fora do cache do navegador, que a entregaria com a pasta já fechada.
        header(res, header::CACHE_CONTROL, if locked { "no-store" } else { "private, max-age=31536000, immutable" });
        header(res, header::ACCEPT_RANGES, "bytes");
    };
    // `^bytes=(\d*)-(\d*)$` com ao menos um número
    let range = ctx.headers.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("bytes=")).and_then(|v| v.split_once('-')).filter(|(a, b)| {
        a.bytes().all(|c| c.is_ascii_digit()) && b.bytes().all(|c| c.is_ascii_digit()) && (!a.is_empty() || !b.is_empty())
    });
    let sizef = size as f64;
    let (status, start, end) = match range {
        Some((a, b)) => {
            let start = if a.is_empty() { (sizef - js_num(b)).max(0.0) } else { js_num(a) };
            let end = if !a.is_empty() && !b.is_empty() { js_num(b).min(sizef - 1.0) } else { sizef - 1.0 };
            if start >= sizef || start > end {
                let mut res = empty(416);
                header(&mut res, header::CONTENT_RANGE, &format!("bytes */{size}"));
                return Ok(res);
            }
            (StatusCode::PARTIAL_CONTENT, start as u64, end as u64)
        }
        None => (StatusCode::OK, 0, size.saturating_sub(1)),
    };
    let len = if size == 0 { 0 } else { end - start + 1 };
    let mut res = Response::new(stream_file(file.file.clone(), start, len));
    *res.status_mut() = status;
    base(&mut res);
    if status == StatusCode::PARTIAL_CONTENT {
        header(&mut res, header::CONTENT_RANGE, &format!("bytes {start}-{end}/{size}"));
    }
    header(&mut res, header::CONTENT_LENGTH, &len.to_string());
    Ok(res)
}

/// Lê `len` bytes do arquivo a partir de `start` em blocos, sem carregar tudo na memória.
fn stream_file(path: std::path::PathBuf, start: u64, len: u64) -> Body {
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    tokio::spawn(async move {
        let mut f = match tokio::fs::File::open(&path).await {
            Ok(f) => f,
            Err(e) => return void(tx.send(Err(e)).await),
        };
        if start > 0 {
            if let Err(e) = f.seek(std::io::SeekFrom::Start(start)).await {
                return void(tx.send(Err(e)).await);
            }
        }
        let mut left = len;
        while left > 0 {
            let mut buf = vec![0u8; left.min(256 * 1024) as usize];
            match f.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    buf.truncate(n);
                    left -= n as u64;
                    if tx.send(Ok(Bytes::from(buf))).await.is_err() {
                        return;
                    }
                }
                Err(e) => return void(tx.send(Err(e)).await),
            }
        }
    });
    Body::from_stream(ReceiverStream::new(rx))
}

fn void<T>(_: T) {}
