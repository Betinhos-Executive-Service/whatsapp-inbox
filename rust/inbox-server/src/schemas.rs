//! Schemas do corpo das rotas, porte dos `z.object` de `server/http.ts` (mensagens do zod preservadas).

use inbox_core::inputs::{ChatPatch, LabelInput, QuickReplyIn};
use inbox_core::wa::ParticipantAction;
use serde_json::Value;

use crate::http::HttpError;
use crate::valid::{Obj, Str, V, bad, len_check, literal_union, n, object, s, str_items};

pub const JID_RE: &str = r"^[A-Za-z0-9_.:-]+@(s\.whatsapp\.net|lid|g\.us)$";
pub const PERSON_RE: &str = r"^[A-Za-z0-9_.:-]+@(s\.whatsapp\.net|lid)$";

fn arr_len(len: usize, min: usize, min_msg: Option<&'static str>, max: usize, max_msg: Option<&'static str>) -> V<()> {
    if len < min {
        if let Some(m) = min_msg {
            return Err(bad(m));
        }
    }
    len_check(len, min, max, max_msg)
}

fn items<'a>(v: &'a Value, what: &str) -> V<&'a Vec<Value>> {
    match v {
        Value::Array(a) => Ok(a),
        other => Err(bad(format!("Invalid input: expected {what}, received {}", crate::valid::kind(other)))),
    }
}

/// Base64 do Node (`Buffer.from(data, "base64")`): ignora o que não é do alfabeto, aceita `-_` e termina no `=`.
pub fn base64_lenient(data: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in data.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

// ---- etiquetas, respostas rápidas, conversa

pub fn labels(v: &Value) -> V<Vec<LabelInput>> {
    let list = items(v, "array")?;
    let mut out = Vec::new();
    for item in list {
        let o = object(item)?;
        let name = o.str("name", s().trim().min(1).max(40))?;
        let description = o.str("description", s().trim().max(300))?;
        let wa_id = o.null_str("waId", s().min(1).max(64))?;
        out.push(LabelInput { name, description, wa_id });
    }
    arr_len(list.len(), 2, Some("Cadastre pelo menos duas etiquetas."), 30, None)?;
    let mut seen = std::collections::HashSet::new();
    if !out.iter().all(|l| seen.insert(l.name.to_lowercase())) {
        return Err(bad("Há etiquetas com o mesmo nome."));
    }
    Ok(out)
}

pub struct PatchIn {
    pub patch: ChatPatch,
    pub note: Option<Option<String>>,
}

pub fn chat_patch(v: &Value) -> V<PatchIn> {
    let o = object(v)?;
    let mut p = ChatPatch::default();
    p.status = o.opt_enum("status", &["aberta", "aguardando", "resolvida"])?;
    p.label = o.null_str("label", s().min(1))?;
    let note = o.null_str("note", s().max(5000))?;
    p.extra_labels = o.opt_str_list("extraLabels", s().min(1).max(30), 0, 20, None)?;
    p.pinned = o.opt_bool("pinned")?;
    p.archived = o.opt_bool("archived")?;
    p.muted_until = o.null_num("mutedUntil", n().int().positive())?.map(|x| x.map(|f| f as i64));
    p.snoozed_until = o.null_num("snoozedUntil", n().int().positive())?.map(|x| x.map(|f| f as i64));
    p.auto_transcribe = o.null_enum("autoTranscribe", &["on", "off"])?;
    p.auto_translate = o.null_enum("autoTranslate", &["on", "off"])?;
    p.translate_lang = o.null_enum("translateLang", &LANGUAGE_CODES)?;
    p.marked_unread = o.opt_bool("markedUnread")?;
    Ok(PatchIn { patch: p, note })
}

pub fn quick_replies(v: &Value) -> V<Vec<QuickReplyIn>> {
    let list = items(v, "array")?;
    let mut out = Vec::new();
    for item in list {
        let o = object(item)?;
        let shortcut = o.str("shortcut", Str { trim: true, re: Some(("^[a-z0-9-]{1,30}$", Some("Atalho: só letras minúsculas, números e hífen, sem espaço."))), ..s() })?;
        let text = o.str("text", s().trim().min_msg(1, "Toda resposta rápida precisa de texto.").max(4096))?;
        out.push(QuickReplyIn { shortcut, text });
    }
    len_check(list.len(), 0, 100, None)?;
    let mut seen = std::collections::HashSet::new();
    if !out.iter().all(|q| seen.insert(q.shortcut.clone())) {
        return Err(bad("Há respostas rápidas com o mesmo atalho."));
    }
    Ok(out)
}

// ---- envio

pub struct Poll {
    pub question: String,
    pub options: Vec<String>,
    pub multiple: bool,
}

pub fn poll(v: &Value) -> V<Poll> {
    let o = object(v)?;
    let question = o.str("question", s().trim().min_msg(1, "Escreva a pergunta.").max(255))?;
    let list = o.req_arr("options")?;
    let options = str_items(list, s().trim().min(1).max(100))?;
    arr_len(list.len(), 2, Some("A enquete precisa de pelo menos duas opções."), 12, Some("A enquete aceita até 12 opções."))?;
    let mut seen = std::collections::HashSet::new();
    if !options.iter().all(|x| seen.insert(x.to_lowercase())) {
        return Err(bad("Há opções repetidas."));
    }
    let multiple = o.bool("multiple")?;
    Ok(Poll { question, options, multiple })
}

pub struct Location {
    pub lat: f64,
    pub lng: f64,
    pub name: Option<String>,
    pub address: Option<String>,
}

pub fn location(v: &Value) -> V<Location> {
    let o = object(v)?;
    let lat = o.num("lat", n().min(-90.0).max(90.0))?;
    let lng = o.num("lng", n().min(-180.0).max(180.0))?;
    let name = o.opt_str("name", s().trim().max(200))?;
    let address = o.opt_str("address", s().trim().max(300))?;
    Ok(Location { lat, lng, name, address })
}

pub enum OpenChat {
    Phone(String),
    Jid(String),
}

pub fn open_chat(v: &Value) -> V<OpenChat> {
    // z.union: com um só ramo que falha sem ser de tipo (zod "aborted"), vale a mensagem dele; senão "Invalid input".
    let invalid = || bad("Invalid input");
    let o = object(v).map_err(|_| invalid())?;
    let aborted = |e: &HttpError| e.message.starts_with("Invalid input: expected");
    let phone = o.str("phone", s().trim().min(1).max(40));
    if let Ok(phone) = phone {
        return Ok(OpenChat::Phone(phone));
    }
    let jid = o.str("jid", Str { re: Some((PERSON_RE, Some("Contato inválido."))), ..s() });
    if let Ok(jid) = jid {
        return Ok(OpenChat::Jid(jid));
    }
    match (phone.unwrap_err(), jid.unwrap_err()) {
        (p, j) if aborted(&p) && !aborted(&j) => Err(j),
        (p, j) if !aborted(&p) && aborted(&j) => Err(p),
        _ => Err(invalid()),
    }
}

pub struct ContactIn {
    pub phone: String,
    pub first_name: String,
    pub last_name: Option<String>,
}

pub fn contact(v: &Value) -> V<ContactIn> {
    let o = object(v)?;
    Ok(ContactIn {
        phone: o.str("phone", s().trim().min_msg(1, "Informe o número.").max(40))?,
        first_name: o.str("firstName", s().trim().min_msg(1, "Informe o nome.").max(100))?,
        last_name: o.opt_str("lastName", s().trim().max(100))?,
    })
}

pub fn participant_jids(o: Obj<'_>, key: &str) -> V<Vec<String>> {
    let list = o.req_arr(key)?;
    let out = str_items(list, Str { re: Some((PERSON_RE, Some("Participante inválido."))), ..s() })?;
    len_check(list.len(), 1, 256, None)?;
    Ok(out)
}

pub fn group_create(v: &Value) -> V<(String, Vec<String>)> {
    let o = object(v)?;
    let subject = o.str("subject", s().trim().min_msg(1, "Dê um nome ao grupo.").max(100))?;
    Ok((subject, participant_jids(o, "participants")?))
}

pub fn participants_update(v: &Value) -> V<(ParticipantAction, Vec<String>)> {
    let o = object(v)?;
    let action = match o.enumv("action", &["add", "remove", "promote", "demote"])?.as_str() {
        "add" => ParticipantAction::Add,
        "remove" => ParticipantAction::Remove,
        "promote" => ParticipantAction::Promote,
        _ => ParticipantAction::Demote,
    };
    Ok((action, participant_jids(o, "participants")?))
}

pub struct Reminder {
    pub due_at: i64,
    pub text: String,
}

pub fn reminder(v: &Value) -> V<Reminder> {
    let o = object(v)?;
    let due_at = o.num("dueAt", n().int().positive())? as i64;
    let text = o.opt_str("text", s().trim().max(300))?.unwrap_or_default();
    Ok(Reminder { due_at, text })
}

pub struct SendIn {
    pub text: String,
    pub quoted_id: Option<String>,
    pub quoted_chat: Option<String>,
    pub mentions: Vec<String>,
    pub mention_all: bool,
    pub id: Option<String>,
}

pub fn send(v: &Value) -> V<SendIn> {
    let o = object(v)?;
    let text = o.str("text", s().trim().min(1).max(65536))?;
    let quoted_id = o.opt_str("quotedId", s().min(1).max(200))?;
    let quoted_chat = o.opt_str("quotedChat", s().min(1).max(200))?;
    let mentions = o.opt_str_list("mentions", Str { re: Some((PERSON_RE, Some("Menção inválida."))), ..s() }, 0, 256, None)?.unwrap_or_default();
    let mention_all = o.opt_bool("mentionAll")?.unwrap_or(false);
    let id = o.opt_str("id", Str { re: Some(("^[0-9A-F]{16,32}$", Some("Id de mensagem inválido."))), ..s() })?;
    Ok(SendIn { text, quoted_id, quoted_chat, mentions, mention_all, id })
}

pub struct FileIn {
    pub file_name: String,
    pub mimetype: String,
    pub data: String,
    pub caption: Option<String>,
    /// Foto e vídeo: prévia gerada pela tela (pixels, miniatura JPEG em base64, duração do vídeo).
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub thumbnail: Option<String>,
    pub seconds: Option<f64>,
}

/// Campos de prévia de foto/vídeo, opcionais; o mesmo formato no envio solto e no álbum.
fn preview_in(o: &Obj<'_>) -> V<(Option<u32>, Option<u32>, Option<String>, Option<f64>)> {
    let px = || n().int().positive().max(100_000.0);
    let width = o.opt_num("width", px())?.map(|x| x as u32);
    let height = o.opt_num("height", px())?.map(|x| x as u32);
    let thumbnail = o.opt_str("thumbnail", s().min(1).max(200_000))?;
    let seconds = o.opt_num("seconds", n().positive().max(86400.0))?;
    Ok((width, height, thumbnail, seconds))
}

pub struct SendMediaIn {
    pub file: FileIn,
    pub ptt: Option<bool>,
    pub view_once: Option<bool>,
    pub quoted_id: Option<String>,
    pub waveform: Option<Vec<u8>>,
    pub sticker: Option<bool>,
}

pub fn send_media(v: &Value) -> V<SendMediaIn> {
    let o = object(v)?;
    let file_name = o.str("fileName", s().trim().min(1).max(255))?;
    let mimetype = o.str("mimetype", s().trim().min(1).max(128))?;
    let data = o.str("data", s().min(1))?;
    let caption = o.opt_str("caption", s().max(4096))?;
    let ptt = o.opt_bool("ptt")?;
    let (width, height, thumbnail, seconds) = preview_in(&o)?;
    let view_once = o.opt_bool("viewOnce")?;
    let quoted_id = o.opt_str("quotedId", s().min(1).max(200))?;
    let waveform = match o.arr("waveform")? {
        None => None,
        Some(list) => {
            let mut w = Vec::with_capacity(list.len());
            for x in list {
                match x {
                    Value::Number(num) => w.push(n().int().min(0.0).max(100.0).check(num.as_f64().unwrap_or(f64::NAN))? as u8),
                    other => return Err(bad(format!("Invalid input: expected number, received {}", crate::valid::kind(other)))),
                }
            }
            if list.len() < 64 {
                return Err(bad("Too small: expected array to have exactly 64 items"));
            }
            if list.len() > 64 {
                return Err(bad("Too big: expected array to have exactly 64 items"));
            }
            Some(w)
        }
    };
    let sticker = o.opt_bool("sticker")?;
    Ok(SendMediaIn { file: FileIn { file_name, mimetype, data, caption, width, height, thumbnail, seconds }, ptt, view_once, quoted_id, waveform, sticker })
}

pub fn album(v: &Value) -> V<(Vec<FileIn>, Option<String>)> {
    let o = object(v)?;
    let list = o.req_arr("files")?;
    let mut files = Vec::new();
    for item in list {
        let f = object(item)?;
        let (width, height, thumbnail, seconds) = preview_in(&f)?;
        files.push(FileIn {
            file_name: f.str("fileName", s().trim().min(1).max(255))?,
            mimetype: f.str("mimetype", s().trim().min(1).max(128))?,
            data: f.str("data", s().min(1))?,
            caption: f.opt_str("caption", s().max(4096))?,
            width,
            height,
            thumbnail,
            seconds,
        });
    }
    arr_len(list.len(), 2, Some("Álbum precisa de pelo menos 2 fotos ou vídeos."), 32, Some("Álbum leva no máximo 32 itens."))?;
    let quoted_id = o.opt_str("quotedId", s().min(1).max(200))?;
    Ok((files, quoted_id))
}

pub struct DraftIn {
    pub text: String,
    pub quoted_id: Option<String>,
    pub source: String,
    pub media: Option<(String, String, String)>,
}

pub fn pending_draft(v: &Value) -> V<DraftIn> {
    let o = object(v)?;
    let text = o.opt_str("text", s().max(65536))?.unwrap_or_default();
    let quoted_id = o.opt_str("quotedId", s().min(1).max(200))?;
    let source = o.opt_str("source", s().trim().min(1).max(40))?.unwrap_or_else(|| "claude".into());
    let media = match o.raw("media") {
        None => None,
        Some(m) => {
            let m = object(m)?;
            Some((m.str("fileName", s().trim().min(1).max(255))?, m.str("mimetype", s().trim().min(1).max(128))?, m.str("data", s().min(1))?))
        }
    };
    Ok(DraftIn { text, quoted_id, source, media })
}

// ---- pequenos

pub fn id_field(v: &Value) -> V<String> {
    object(v)?.str("id", s().min(1).max(200))
}

pub fn vote(v: &Value) -> V<(String, Vec<String>)> {
    let o = object(v)?;
    let id = o.str("id", s().min(1).max(200))?;
    let options = o.str_list("options", s().max(100), 0, 12)?;
    Ok((id, options))
}

pub fn sticker(v: &Value) -> V<(String, String)> {
    let o = object(v)?;
    let chat = o.str("chatJid", Str { re: Some((JID_RE, Some("Conversa inválida."))), ..s() })?;
    Ok((chat, o.str("id", s().min(1).max(200))?))
}

pub fn star(v: &Value) -> V<(String, bool)> {
    let o = object(v)?;
    Ok((o.str("id", s().min(1).max(200))?, o.bool("starred")?))
}

pub fn pin(v: &Value) -> V<(String, Option<i64>)> {
    let o = object(v)?;
    let id = o.str("id", s().min(1).max(200))?;
    Ok((id, literal_union(o, "seconds", &[86400, 604800, 2592000], true)?))
}

pub fn ephemeral(v: &Value) -> V<i64> {
    let o = object(v)?;
    Ok(literal_union(o, "seconds", &[0, 86400, 604800, 7776000], false)?.unwrap_or(0))
}

pub fn blocked(v: &Value) -> V<bool> {
    object(v)?.bool("blocked")
}

pub fn group_info(v: &Value) -> V<inbox_core::wa::GroupInfo> {
    let o = object(v)?;
    Ok(inbox_core::wa::GroupInfo {
        subject: o.opt_str("subject", s().trim().min_msg(1, "O grupo precisa de um nome.").max(100))?,
        description: o.opt_str("description", s().trim().max(2048))?,
    })
}

/// Permissões do grupo: só as enviadas mudam.
pub fn group_settings(v: &Value) -> V<Vec<inbox_core::wa::GroupSetting>> {
    use inbox_core::wa::{GroupSetting, GroupWho};
    let o = object(v)?;
    let who = |k: &str| -> V<Option<GroupWho>> { Ok(o.opt_enum(k, &["all", "admins"])?.map(|w| GroupWho::admins_if(w == "admins"))) };
    let list: Vec<GroupSetting> = [
        who("editInfo")?.map(GroupSetting::EditInfo),
        who("sendMessages")?.map(GroupSetting::SendMessages),
        who("addMembers")?.map(GroupSetting::AddMembers),
        o.opt_bool("approval")?.map(GroupSetting::Approval),
    ]
    .into_iter()
    .flatten()
    .collect();
    if list.is_empty() {
        return Err(bad("Nada para mudar."));
    }
    Ok(list)
}

pub fn delete(v: &Value) -> V<(String, String)> {
    let o = object(v)?;
    Ok((o.str("id", s().min(1).max(200))?, o.enumv("mode", &["everyone", "me"])?))
}

pub fn edit(v: &Value) -> V<(String, String)> {
    let o = object(v)?;
    Ok((o.str("id", s().min(1).max(200))?, o.str("text", s().trim().min(1).max(65536))?))
}

pub fn forward(v: &Value) -> V<(String, String)> {
    let o = object(v)?;
    Ok((o.str("id", s().min(1).max(200))?, o.str("to", s().min(1).max(200))?))
}

pub fn typing(v: &Value) -> V<String> {
    object(v)?.enumv("state", &["composing", "paused"])
}

pub fn react(v: &Value) -> V<(String, String)> {
    let o = object(v)?;
    Ok((o.str("id", s().min(1).max(200))?, o.str("emoji", s().max(32))?))
}

pub fn send_contacts(v: &Value) -> V<Vec<inbox_core::wa::ContactCard>> {
    let o = object(v)?;
    let list = o.req_arr("contacts")?;
    let mut out = Vec::new();
    for item in list {
        let c = object(item)?;
        out.push(inbox_core::wa::ContactCard {
            name: c.str("name", s().trim().min(1).max(200))?,
            phone: c.str("phone", Str { re: Some(("^[0-9]{8,15}$", Some("Número inválido."))), ..s() })?,
        });
    }
    len_check(list.len(), 1, 20, None)?;
    Ok(out)
}

pub fn voucher_body(v: &Value) -> V<(String, crate::voucher::Voucher)> {
    let o = object(v)?;
    let legenda = o.opt_str("legenda", s().max(4096))?.unwrap_or_default();
    let voucher = crate::voucher::voucher_schema(o.raw("voucher").unwrap_or(&Value::Null)).map_err(bad)?;
    Ok((legenda, voucher))
}

pub fn photo_data(v: &Value) -> V<String> {
    object(v)?.str("data", s().min(1))
}

pub fn reset_reconnect(v: &Value) -> V<bool> {
    object(v)?.bool("reconnect")
}

pub fn usage_rate(v: &Value) -> V<Option<f64>> {
    let o = object(v)?;
    match o.raw("rate") {
        Some(Value::Null) => Ok(None),
        _ => Ok(Some(o.num("rate", n().positive().max(100.0))?)),
    }
}

pub fn force(v: &Value) -> V<Option<bool>> {
    object(v)?.opt_bool("force")
}

const DEEPSEEK_MODELS: [&str; 2] = ["deepseek-v4-pro", "deepseek-flash"];
const CLAUDE_MODELS: [&str; 4] = ["sonnet", "opus", "fable", "haiku"];

pub fn ai_provider(v: &Value) -> V<String> {
    object(v)?.enumv("provider", &["deepseek", "claude"])
}

pub fn ai_deepseek_model(v: &Value) -> V<String> {
    object(v)?.enumv("model", &DEEPSEEK_MODELS)
}

pub fn ai_claude_model(v: &Value) -> V<String> {
    object(v)?.enumv("model", &CLAUDE_MODELS)
}

/// Escolha do modelo dos resumos: só os campos enviados (objeto JSON para mesclar com a escolha atual).
pub fn ai_summary_model(v: &Value) -> V<Value> {
    let o = object(v)?;
    let mut out = serde_json::Map::new();
    for (k, options) in [("provider", &["same", "deepseek", "claude"][..]), ("deepseekModel", &DEEPSEEK_MODELS[..]), ("claudeModel", &CLAUDE_MODELS[..])] {
        if let Some(x) = o.opt_enum(k, options)? {
            out.insert(k.into(), Value::String(x));
        }
    }
    Ok(Value::Object(out))
}

/// `{ options: objeto | null }`: os campos do objeto nunca falham (`.catch` no zod), quem normaliza é o chamador.
pub fn ai_options(v: &Value) -> V<Option<&Value>> {
    let o = object(v)?;
    match o.raw("options") {
        Some(Value::Null) => Ok(None),
        Some(x @ Value::Object(_)) => Ok(Some(x)),
        Some(other) => Err(bad(format!("Invalid input: expected object, received {}", crate::valid::kind(other)))),
        None => Err(bad("Invalid input: expected object, received undefined")),
    }
}

pub fn ai_jev_context(v: &Value) -> V<Option<i64>> {
    let o = object(v)?;
    match o.raw("messages") {
        Some(Value::Null) => Ok(None),
        _ => Ok(Some(o.num("messages", n().int().min(10.0).max(100.0))? as i64)),
    }
}

pub fn ai_instructions(v: &Value) -> V<Option<String>> {
    let o = object(v)?;
    match o.raw("text") {
        Some(Value::Null) => Ok(None),
        _ => Ok(Some(o.str("text", s().max(2000))?)),
    }
}

pub fn draft(v: &Value) -> V<String> {
    Ok(object(v)?.opt_str("text", s().max(10000))?.unwrap_or_default())
}

pub struct SettingsIn {
    pub prefs: Option<serde_json::Map<String, Value>>,
    pub jev: Option<Option<String>>,
    pub deepseek: Option<Option<String>>,
    pub groq: Option<Option<String>>,
    pub anthropic: Option<Option<String>>,
    pub auto_transcribe: Option<bool>,
    pub auto_summarize: Option<bool>,
    pub auto_classify: Option<bool>,
    pub classify_provider: Option<String>,
    pub translate_lang: Option<String>,
    pub auto_translate: Option<bool>,
}

fn prefs_partial(v: &Value) -> V<serde_json::Map<String, Value>> {
    let o = object(v)?;
    let hhmm = Str { re: Some((r"^([01][0-9]|2[0-3]):[0-5][0-9]$", None)), ..s() };
    let mut out = serde_json::Map::new();
    let bools = ["notifyEnabled", "notifySound", "notifyPreview"];
    for k in bools {
        if let Some(b) = o.opt_bool(k)? {
            out.insert(k.into(), Value::Bool(b));
        }
    }
    for k in ["quietStart", "quietEnd"] {
        if let Some(x) = o.null_str(k, hhmm)? {
            out.insert(k.into(), x.map(Value::String).unwrap_or(Value::Null));
        }
    }
    for k in ["startWithWindows", "startMinimized", "sendTyping"] {
        if let Some(b) = o.opt_bool(k)? {
            out.insert(k.into(), Value::Bool(b));
        }
    }
    if let Some(t) = o.opt_enum("theme", &["system", "light", "dark"])? {
        out.insert("theme".into(), Value::String(t));
    }
    let styles: [(&str, &[&str]); 5] = [
        ("uiStyle", &["classic", "minimal", "glass"]),
        ("accent", &["blue", "green", "purple", "orange", "graphite"]),
        ("textSize", &["small", "normal", "large"]),
        ("density", &["comfortable", "compact"]),
        ("corners", &["rounded", "square"]),
    ];
    for (k, allowed) in styles {
        if let Some(t) = o.opt_enum(k, allowed)? {
            out.insert(k.into(), Value::String(t));
        }
    }
    for k in ["reduceMotion", "useStatus", "useLabels", "useAiClassify", "usePriority", "usePersona", "videoCalls"] {
        if let Some(b) = o.opt_bool(k)? {
            out.insert(k.into(), Value::Bool(b));
        }
    }
    for k in ["pushToTalk", "camera"] {
        if let Some(x) = o.raw(k) {
            if !crate::prefs::valid(k, x) {
                return Err(bad(format!("Invalid input: {k}")));
            }
            out.insert(k.into(), x.clone());
        }
    }
    Ok(out)
}

pub fn settings(v: &Value) -> V<SettingsIn> {
    let o = object(v)?;
    let prefs = match o.raw("prefs") {
        None => None,
        Some(p) => Some(prefs_partial(p)?),
    };
    let key = || s().trim().min(10).max(500);
    Ok(SettingsIn {
        prefs,
        jev: o.null_str("jevApiKey", key())?,
        deepseek: o.null_str("deepseekApiKey", key())?,
        groq: o.null_str("groqApiKey", key())?,
        anthropic: o.null_str("anthropicApiKey", key())?,
        auto_transcribe: o.opt_bool("autoTranscribe")?,
        auto_summarize: o.opt_bool("autoSummarize")?,
        auto_classify: o.opt_bool("autoClassify")?,
        classify_provider: o.opt_enum("classifyProvider", &["jev", "deepseek"])?,
        translate_lang: o.opt_enum("translateLang", &LANGUAGE_CODES)?,
        auto_translate: o.opt_bool("autoTranslate")?,
    })
}

/// Códigos aceitos (a ordem de `inbox_ai::translate::LANGUAGES`).
const LANGUAGE_CODES: [&str; 10] = {
    let l = inbox_ai::translate::LANGUAGES;
    [l[0].0, l[1].0, l[2].0, l[3].0, l[4].0, l[5].0, l[6].0, l[7].0, l[8].0, l[9].0]
};

/// Corpo de `POST /api/translate`: `{ jid, text }` (texto aparado, até 4000).
pub fn translate(v: &Value) -> V<(String, String)> {
    let o = object(v)?;
    Ok((o.str("jid", s().min(1).max(200))?, o.str("text", s().trim().min(1).max(4000))?))
}

/// Corpo de `POST /api/calls/:id/reject`: texto opcional enviado no chat junto com a recusa.
pub fn call_reject(v: &Value) -> V<Option<String>> {
    let o = object(v)?;
    o.opt_str("message", s().trim().min(1).max(1000))
}

/// Corpo de `POST /api/chats/:jid/call`: `{ video? }`.
pub fn call_start(v: &Value) -> V<bool> {
    Ok(object(v)?.opt_bool("video")?.unwrap_or(false))
}

/// Corpo de `POST /api/calls/:id/accept`: `{ camera? }`; sem ele, atende com a câmera.
pub fn call_accept(v: &Value) -> V<bool> {
    Ok(object(v)?.opt_bool("camera")?.unwrap_or(true))
}

/// Corpo de `POST /api/calls/:id/camera`: `{ on, id? }`.
pub fn call_camera(v: &Value) -> V<(bool, Option<String>)> {
    let o = object(v)?;
    Ok((o.bool("on")?, o.opt_str("id", s().min(1).max(500))?))
}

/// Corpo de `POST /api/calls/:id/video`: `{ accept? }`; sem ele, pede vídeo.
pub fn call_video(v: &Value) -> V<bool> {
    Ok(object(v)?.opt_bool("accept")?.unwrap_or(false))
}

/// Corpo de `POST /api/calls/:id/mute`.
pub fn call_mute(v: &Value) -> V<bool> {
    object(v)?.bool("muted")
}

/// Corpo de `POST /api/calls/device`: `id` obrigatório, `null` = padrão do sistema.
pub fn call_device(v: &Value) -> V<Option<String>> {
    let o = object(v)?;
    if matches!(o.raw("id"), Some(Value::Null)) {
        return Ok(None);
    }
    o.str("id", s().min(1).max(500)).map(Some)
}

/// Corpo de `POST /api/transcribe-recording`.
pub fn transcribe_recording(v: &Value) -> V<()> {
    let o = object(v)?;
    o.str("data", s().min(1))?;
    o.enumv("mimetype", &["audio/webm", "audio/ogg"])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mensagens() {
        assert_eq!(labels(&json!([{"name":"a","description":""}])).err().unwrap().message, "Cadastre pelo menos duas etiquetas.");
        assert_eq!(poll(&json!({"question":"x","options":["a","A"],"multiple":true})).err().unwrap().message, "Há opções repetidas.");
        assert_eq!(base64_lenient("aGk="), b"hi");
        assert_eq!(pin(&json!({"id":"a","seconds":5})).err().unwrap().message, "Invalid input");
        assert_eq!(open_chat(&json!({})).err().unwrap().message, "Invalid input");
    }

    #[test]
    fn corpos_das_chamadas() {
        assert_eq!(call_reject(&json!({})).unwrap(), None);
        assert_eq!(call_reject(&json!({"message":"  Já te retorno.  "})).unwrap().as_deref(), Some("Já te retorno."));
        assert!(call_reject(&json!({"message":""})).is_err());
        assert!(call_reject(&json!({"message":5})).is_err());
        assert!(call_reject(&json!("x")).is_err());
        assert!(call_mute(&json!({"muted":true})).unwrap());
        assert!(!call_mute(&json!({"muted":false})).unwrap());
        assert!(call_mute(&json!({})).is_err());
        assert!(call_mute(&json!({"muted":"sim"})).is_err());
        assert_eq!(call_device(&json!({"id":"Fone"})).unwrap().as_deref(), Some("Fone"));
        assert_eq!(call_device(&json!({"id":null})).unwrap(), None);
        assert!(call_device(&json!({})).is_err());
        assert!(call_device(&json!({"id":""})).is_err());
    }

    #[test]
    fn prefs_de_aparencia_passam_e_invalidas_falham() {
        let ok = prefs_partial(&json!({"uiStyle":"glass","accent":"graphite","textSize":"small","density":"compact","corners":"square","reduceMotion":true})).unwrap();
        assert_eq!(ok["uiStyle"], "glass");
        assert_eq!(ok["reduceMotion"], true);
        assert_eq!(ok.len(), 6);
        assert!(prefs_partial(&json!({"uiStyle":"neon"})).is_err());
        assert!(prefs_partial(&json!({"density":"x"})).is_err());
    }
}
