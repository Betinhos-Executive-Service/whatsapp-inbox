//! Porte de `server/text.ts`: conteúdo do WhatsApp em texto, mídia, ação, contexto e dados ricos.
//! Mesmas regras e mesmos textos; o JSON sai na ordem de chaves do Node.

use std::borrow::Cow;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use inbox_core::js::js_trim;
use inbox_core::types::js_f64;
use serde::Serialize;
use whatsapp_rust::waproto::whatsapp as wa;
use wa::message as m;

use crate::fields::present_fields;

pub fn b64(bytes: &[u8]) -> String {
    B64.encode(bytes)
}

/// `normalizeMessageContent` do Baileys: tira até 5 embrulhos (temporária, visualização única, edição...).
pub fn normalize(msg: &wa::Message) -> Option<&wa::Message> {
    let mut c = msg;
    for _ in 0..5 {
        let inner = [
            &c.ephemeral_message,
            &c.view_once_message,
            &c.document_with_caption_message,
            &c.view_once_message_v2,
            &c.view_once_message_v2_extension,
            &c.edited_message,
            &c.associated_child_message,
            &c.group_status_message,
            &c.group_status_message_v2,
        ]
        .into_iter()
        .find_map(|f| f.as_option());
        match inner {
            None => break,
            Some(fp) => c = fp.message.as_option()?,
        }
    }
    Some(c)
}

/// Tipos que não são mensagem para o usuário (IGNORED do text.ts).
fn ignored(k: &str) -> bool {
    matches!(
        k,
        "protocolMessage"
            | "reactionMessage"
            | "senderKeyDistributionMessage"
            | "messageContextInfo"
            | "pollUpdateMessage"
            | "keepInChatMessage"
            | "pinInChatMessage"
            | "encReactionMessage"
            | "albumMessage"
            | "editedMessage"
            | "associatedChildMessage"
            | "placeholderMessage"
            | "messageHistoryBundle"
            | "secretEncryptedMessage"
    )
}

/// Primeiro tipo de conteúdo que conta (o `Object.keys(content).find(...)` do text.ts).
pub fn content_type(c: &wa::Message) -> Option<&'static str> {
    present_fields(c, |k| !ignored(k))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Extracted {
    pub text: String,
    pub kind: Cow<'static, str>,
}

fn ex(text: impl Into<String>, kind: &'static str) -> Extracted {
    Extracted { text: text.into(), kind: Cow::Borrowed(kind) }
}

// ---- mídia

/// Campos de mídia comuns aos cinco tipos.
struct MediaView<'a> {
    kind: &'static str,
    media_key: Option<&'a [u8]>,
    direct_path: Option<&'a str>,
    url: Option<&'a str>,
    mimetype: Option<&'a str>,
    file_name: Option<&'a str>,
    file_length: Option<u64>,
    seconds: Option<u32>,
    ptt: Option<bool>,
    waveform: Option<&'a [u8]>,
}

macro_rules! view {
    ($kind:expr, $x:expr, $fname:expr, $secs:expr, $ptt:expr, $wave:expr) => {
        MediaView {
            kind: $kind,
            media_key: $x.media_key.as_deref(),
            direct_path: $x.direct_path.as_deref(),
            url: $x.url.as_deref(),
            mimetype: $x.mimetype.as_deref(),
            file_name: $fname,
            file_length: $x.file_length,
            seconds: $secs,
            ptt: $ptt,
            waveform: $wave,
        }
    };
}

fn media_view(c: &wa::Message) -> Option<MediaView<'_>> {
    // Ordem do número do campo: imagem 3, documento 7, áudio 8, vídeo 9, figurinha 26, ptv 66.
    if let Some(x) = c.image_message.as_option() {
        return Some(view!("image", x, None, None, None, None));
    }
    if let Some(x) = c.document_message.as_option() {
        return Some(view!("document", x, x.file_name.as_deref(), None, None, None));
    }
    if let Some(x) = c.audio_message.as_option() {
        return Some(view!("audio", x, None, x.seconds, x.ptt, x.waveform.as_deref()));
    }
    if let Some(x) = c.video_message.as_option() {
        return Some(view!("video", x, None, x.seconds, None, None));
    }
    if let Some(x) = c.sticker_message.as_option() {
        return Some(view!("sticker", x, None, None, None, None));
    }
    if let Some(x) = c.ptv_message.as_option() {
        return Some(view!("video", x, None, x.seconds, None, None));
    }
    None
}

fn default_mime(kind: &str) -> &'static str {
    match kind {
        "image" => "image/jpeg",
        "video" => "video/mp4",
        "audio" => "audio/ogg",
        "sticker" => "image/webp",
        _ => "application/octet-stream",
    }
}

/// `MediaRef` do text.ts como é gravado (`JSON.stringify` com `album` sempre presente).
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MediaJson {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub media_key: String,
    pub direct_path: Option<String>,
    pub url: Option<String>,
    pub mimetype: String,
    pub file_name: Option<String>,
    pub size: Option<u64>,
    pub seconds: Option<u32>,
    pub ptt: bool,
    pub waveform: Option<Vec<u8>>,
    pub album: Option<String>,
}

pub fn extract_media(c: &wa::Message) -> Option<MediaJson> {
    let v = media_view(c)?;
    let key = v.media_key?;
    if v.direct_path.is_none_or(str::is_empty) && v.url.is_none_or(str::is_empty) {
        return None;
    }
    let ptt = v.ptt == Some(true);
    Some(MediaJson {
        kind: v.kind,
        media_key: b64(key),
        direct_path: v.direct_path.map(str::to_owned),
        url: v.url.map(str::to_owned),
        mimetype: match v.mimetype {
            Some(s) if !s.is_empty() => s.split(';').next().unwrap_or(s).to_owned(),
            _ => default_mime(v.kind).to_owned(),
        },
        file_name: v.file_name.map(str::to_owned),
        size: v.file_length,
        seconds: v.seconds.filter(|s| *s > 0),
        ptt,
        waveform: if ptt { v.waveform.filter(|w| !w.is_empty()).map(<[u8]>::to_vec) } else { None },
        album: None,
    })
}

fn association(c: &wa::Message) -> Option<&wa::MessageAssociation> {
    c.message_context_info.as_option()?.message_association.as_option()
}

/// Id do cabeçalho do álbum (messageAssociation tipo MEDIA_ALBUM), ou None.
pub fn album_parent_id(content: &wa::Message, raw: Option<&wa::Message>) -> Option<String> {
    let assoc = association(content).or_else(|| raw.and_then(association))?;
    if assoc.association_type != Some(wa::message_association::AssociationType::MEDIA_ALBUM) {
        return None;
    }
    assoc.parent_message_key.as_option()?.id.clone().filter(|s| !s.is_empty())
}

// ---- ações

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Edit { id: String, text: String },
    Reaction { id: String, emoji: String },
}

fn key_id(k: &wa::MessageKey) -> Option<&str> {
    k.id.as_deref().filter(|s| !s.is_empty())
}

pub fn extract_action(c: &wa::Message) -> Option<Action> {
    if let Some(r) = c.reaction_message.as_option()
        && let Some(id) = r.key.as_option().and_then(key_id)
    {
        return Some(Action::Reaction { id: id.to_owned(), emoji: r.text.clone().unwrap_or_default() });
    }
    let p = c.protocol_message.as_option()?;
    let id = p.key.as_option().and_then(key_id)?;
    if p.r#type == Some(m::protocol_message::Type::MESSAGE_EDIT) {
        let edited = p.edited_message.as_option().and_then(extract_text)?;
        return Some(Action::Edit { id: id.to_owned(), text: edited.text });
    }
    None
}

pub const EDIT_WINDOW_MS: i64 = 15 * 60_000;
pub const REVOKE_WINDOW_MS: i64 = 60 * 3_600_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Edit,
    Revoke,
}

/// Motivo de não poder editar ou apagar a mensagem; None = pode.
pub fn sent_change_error(from_me: bool, kind: &str, at: i64, deleted_at: Option<i64>, change: Change, now: i64) -> Option<&'static str> {
    if !from_me {
        return Some("Só dá para mudar mensagens enviadas por você.");
    }
    if deleted_at.is_some() {
        return Some("Esta mensagem já foi apagada.");
    }
    if change == Change::Edit && kind != "text" {
        return Some("Só mensagens de texto podem ser editadas.");
    }
    if change == Change::Edit && now - at > EDIT_WINDOW_MS {
        return Some("O WhatsApp só permite editar até 15 minutos depois do envio.");
    }
    if change == Change::Revoke && now - at > REVOKE_WINDOW_MS {
        return Some("O WhatsApp só permite apagar para todos até 60 horas depois do envio.");
    }
    None
}

fn with_caption(label: &str, caption: Option<&str>) -> String {
    let c = caption.map(js_trim).unwrap_or("");
    if c.is_empty() { label.to_owned() } else { format!("{label} {c}") }
}

// ---- visualização única

pub const VIEW_ONCE_KIND: &str = "view_once";

pub fn view_once_label(t: &str) -> Option<&'static str> {
    match t {
        "imageMessage" => Some("Foto"),
        "videoMessage" => Some("Vídeo"),
        "audioMessage" => Some("Áudio"),
        _ => None,
    }
}

pub fn view_once_text(what: Option<&str>, from_me: bool) -> Extracted {
    let what = what.unwrap_or("Mídia");
    let text = if from_me { format!("[{what} de visualização única]") } else { format!("[{what} de visualização única] Abra no celular para ver.") };
    ex(text, VIEW_ONCE_KIND)
}

/// Tipo da mídia dentro do embrulho de visualização única, ou None.
pub fn view_once_wrapper(msg: Option<&wa::Message>) -> Option<&'static str> {
    let msg = msg?;
    let fp = msg.view_once_message.as_option().and_then(|f| f.message.as_option());
    let fp = fp.or_else(|| msg.view_once_message_v2.as_option().and_then(|f| f.message.as_option()));
    let inner = fp.or_else(|| msg.view_once_message_v2_extension.as_option().and_then(|f| f.message.as_option()))?;
    content_type(inner).filter(|t| view_once_label(t).is_some())
}

// ---- texto

fn view_once_flag(c: &wa::Message, t: &str) -> bool {
    let v = match t {
        "imageMessage" => c.image_message.as_option().and_then(|x| x.view_once),
        "videoMessage" => c.video_message.as_option().and_then(|x| x.view_once),
        "audioMessage" => c.audio_message.as_option().and_then(|x| x.view_once),
        _ => None,
    };
    v == Some(true)
}

fn poll_creation<'a>(c: &'a wa::Message, t: &str) -> Option<&'a m::PollCreationMessage> {
    match t {
        "pollCreationMessage" => c.poll_creation_message.as_option(),
        "pollCreationMessageV2" => c.poll_creation_message_v2.as_option(),
        "pollCreationMessageV3" => c.poll_creation_message_v3.as_option(),
        _ => None,
    }
}

/// Converte a mensagem em texto exibível; None para o que não deve aparecer.
pub fn extract_text(c: &wa::Message) -> Option<Extracted> {
    let t = content_type(c)?;
    if view_once_flag(c, t) {
        return Some(view_once_text(view_once_label(t), false));
    }
    let r = match t {
        "conversation" => {
            let s = c.conversation.as_deref()?;
            if js_trim(s).is_empty() { return None }
            ex(s, "text")
        }
        "extendedTextMessage" => {
            let s = c.extended_text_message.as_option()?.text.as_deref()?;
            if js_trim(s).is_empty() { return None }
            ex(s, "text")
        }
        "imageMessage" => ex(with_caption("[Imagem]", c.image_message.as_option()?.caption.as_deref()), "image"),
        "videoMessage" => {
            let v = c.video_message.as_option()?;
            ex(with_caption(if v.gif_playback == Some(true) { "[GIF]" } else { "[Vídeo]" }, v.caption.as_deref()), "video")
        }
        "audioMessage" => ex(if c.audio_message.as_option()?.ptt == Some(true) { "[Áudio]" } else { "[Arquivo de áudio]" }, "audio"),
        "documentMessage" => {
            let d = c.document_message.as_option()?;
            let label = format!("[Documento] {}", d.file_name.as_deref().unwrap_or(""));
            ex(with_caption(js_trim(&label), d.caption.as_deref()), "document")
        }
        "stickerMessage" => ex("[Figurinha]", "sticker"),
        "locationMessage" => {
            let l = c.location_message.as_option()?;
            ex(with_caption("[Localização]", l.name.as_deref().or(l.address.as_deref())), "location")
        }
        "liveLocationMessage" => ex("[Localização]", "location"),
        "contactMessage" => ex(with_caption("[Contato]", c.contact_message.as_option()?.display_name.as_deref()), "contact"),
        "contactsArrayMessage" => ex(with_caption("[Contatos]", c.contacts_array_message.as_option()?.display_name.as_deref()), "contact"),
        "pollCreationMessage" | "pollCreationMessageV2" | "pollCreationMessageV3" => ex(with_caption("[Enquete]", poll_creation(c, t)?.name.as_deref()), "poll"),
        "buttonsResponseMessage" => {
            let b = c.buttons_response_message.as_option()?;
            let text = match &b.response {
                Some(m::buttons_response_message::Response::SelectedDisplayText(s)) => s.clone(),
                _ => "[Resposta]".to_owned(),
            };
            ex(text, "text")
        }
        "listResponseMessage" => ex(c.list_response_message.as_option()?.title.clone().unwrap_or_else(|| "[Resposta]".into()), "text"),
        "templateButtonReplyMessage" => ex(c.template_button_reply_message.as_option()?.selected_display_text.clone().unwrap_or_else(|| "[Resposta]".into()), "text"),
        "ptvMessage" => ex("[Vídeo]", "video"),
        "lottieStickerMessage" => ex("[Figurinha]", "sticker"),
        "eventMessage" => ex(with_caption("[Evento]", c.event_message.as_option()?.name.as_deref()), "other"),
        "groupInviteMessage" => ex(with_caption("[Convite de grupo]", c.group_invite_message.as_option()?.group_name.as_deref()), "other"),
        "interactiveMessage" => {
            let body = c.interactive_message.as_option()?.body.as_option().and_then(|b| b.text.as_deref()).map(js_trim).unwrap_or("");
            if body.is_empty() { ex("[Mensagem interativa]", "other") } else { ex(body, "text") }
        }
        "templateMessage" => {
            let h = c.template_message.as_option()?.hydrated_template.as_option().and_then(|h| h.hydrated_content_text.as_deref()).map(js_trim).unwrap_or("");
            ex(if h.is_empty() { "[Mensagem de modelo]" } else { h }, "other")
        }
        "requestPhoneNumberMessage" => ex("[Pedido de número de telefone]", "other"),
        "callLogMesssage" => ex(call_text(&call_from_log(c.call_log_messsage.as_option()?)), "call"),
        other => Extracted { text: "[Mensagem não suportada]".into(), kind: Cow::Owned(format!("other:{other}")) },
    };
    Some(r)
}

// ---- contexto

#[derive(Clone, Debug, PartialEq)]
pub struct QuotedCtx {
    pub id: String,
    pub participant: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MessageContext {
    pub quoted: Option<QuotedCtx>,
    pub mentions: Vec<String>,
    /// 0 = não encaminhada, 1 = "Encaminhada", 2 = "Encaminhada muitas vezes".
    pub forwarded: i64,
}

pub const FORWARDED_MANY: u32 = 5;

/// `contextInfo` do tipo de conteúdo (os tipos que o trazem).
fn context_info<'a>(c: &'a wa::Message, t: &str) -> Option<&'a wa::ContextInfo> {
    let f = match t {
        "extendedTextMessage" => &c.extended_text_message.as_option()?.context_info,
        "imageMessage" => &c.image_message.as_option()?.context_info,
        "videoMessage" => &c.video_message.as_option()?.context_info,
        "ptvMessage" => &c.ptv_message.as_option()?.context_info,
        "audioMessage" => &c.audio_message.as_option()?.context_info,
        "documentMessage" => &c.document_message.as_option()?.context_info,
        "stickerMessage" => &c.sticker_message.as_option()?.context_info,
        "locationMessage" => &c.location_message.as_option()?.context_info,
        "liveLocationMessage" => &c.live_location_message.as_option()?.context_info,
        "contactMessage" => &c.contact_message.as_option()?.context_info,
        "contactsArrayMessage" => &c.contacts_array_message.as_option()?.context_info,
        "pollCreationMessage" | "pollCreationMessageV2" | "pollCreationMessageV3" => &poll_creation(c, t)?.context_info,
        "buttonsResponseMessage" => &c.buttons_response_message.as_option()?.context_info,
        "listResponseMessage" => &c.list_response_message.as_option()?.context_info,
        "templateButtonReplyMessage" => &c.template_button_reply_message.as_option()?.context_info,
        "eventMessage" => &c.event_message.as_option()?.context_info,
        "groupInviteMessage" => &c.group_invite_message.as_option()?.context_info,
        "interactiveMessage" => &c.interactive_message.as_option()?.context_info,
        "templateMessage" => &c.template_message.as_option()?.context_info,
        _ => return None,
    };
    f.as_option()
}

/// `slice(0, n)` do JavaScript (unidades UTF-16), sem partir um caractere.
pub fn slice_utf16(s: &str, n: usize) -> &str {
    let mut units = 0;
    for (i, ch) in s.char_indices() {
        units += ch.len_utf16();
        if units > n {
            return &s[..i];
        }
    }
    s
}

pub fn extract_context(c: &wa::Message) -> MessageContext {
    let mut out = MessageContext::default();
    let Some(info) = content_type(c).and_then(|t| context_info(c, t)) else { return out };
    let score = info.forwarding_score.unwrap_or(0);
    if info.is_forwarded == Some(true) || score > 0 {
        out.forwarded = if score >= FORWARDED_MANY { 2 } else { 1 };
    }
    out.mentions.clone_from(&info.mentioned_jid);
    if let (Some(id), Some(q)) = (info.stanza_id.as_deref().filter(|s| !s.is_empty()), info.quoted_message.as_option()) {
        let text = extract_text(q).map(|e| e.text);
        let text = text.as_deref().unwrap_or("[Mensagem]");
        out.quoted = Some(QuotedCtx { id: id.to_owned(), participant: info.participant.clone(), text: slice_utf16(text, 500).to_owned() });
    }
    out
}

/// Apagada para todos: id da mensagem revogada.
pub fn revoked_id(c: &wa::Message) -> Option<&str> {
    let p = c.protocol_message.as_option()?;
    if p.r#type != Some(m::protocol_message::Type::REVOKE) {
        return None;
    }
    p.key.as_option().and_then(key_id)
}

// ---- ligação

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CallOutcome {
    Ringing,
    Missed,
    Rejected,
    Connected,
    Elsewhere,
    Failed,
}

/// Na ordem de `callFromLog` (video, outcome, seconds, group, outgoing).
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
pub struct CallInfo {
    pub video: bool,
    pub outcome: CallOutcome,
    pub seconds: Option<i64>,
    pub group: bool,
    pub outgoing: bool,
}

fn call_from_log(l: &m::CallLogMessage) -> CallInfo {
    use CallOutcome::*;
    let outcome = match l.call_outcome.map(|o| o as i32).unwrap_or(1) {
        0 => Connected,
        2 => Failed,
        3 => Rejected,
        4 => Elsewhere,
        5 => Ringing,
        _ => Missed,
    };
    CallInfo { video: l.is_video == Some(true), outcome, seconds: l.duration_secs.filter(|s| *s > 0), group: l.participants.len() > 1, outgoing: false }
}

fn js_round(x: f64) -> i64 {
    (x + 0.5).floor() as i64
}

fn duration(s: i64) -> String {
    if s < 60 {
        format!("{s} s")
    } else if s < 3600 {
        format!("{} min", js_round(s as f64 / 60.0))
    } else {
        format!("{} h {} min", s / 3600, js_round((s % 3600) as f64 / 60.0))
    }
}

pub fn call_text(c: &CallInfo) -> String {
    let what = format!("Chamada de {}{}", if c.video { "vídeo" } else { "voz" }, if c.group { " em grupo" } else { "" });
    match c.outcome {
        CallOutcome::Ringing => format!("{what} recebida. Atenda no celular."),
        CallOutcome::Missed => format!("{what} {}", if c.outgoing { "não atendida" } else { "perdida" }),
        CallOutcome::Rejected => format!("{what} recusada"),
        CallOutcome::Elsewhere => format!("{what} atendida em outro aparelho"),
        CallOutcome::Failed => format!("{what} não completada"),
        CallOutcome::Connected => match c.seconds {
            Some(s) if s != 0 => format!("{what} · {}", duration(s)),
            _ => what,
        },
    }
}

/// Extra de ligação montado no whatsapp.ts (aviso de perdida e `onCall`): ordem video, group, outcome, seconds, outgoing.
pub fn call_extra_json(c: &CallInfo) -> String {
    #[derive(Serialize)]
    struct J<'a> {
        #[serde(rename = "type")]
        t: &'a str,
        video: bool,
        group: bool,
        outcome: CallOutcome,
        seconds: Option<i64>,
        outgoing: bool,
    }
    serde_json::to_string(&J { t: "call", video: c.video, group: c.group, outcome: c.outcome, seconds: c.seconds, outgoing: c.outgoing }).unwrap_or_default()
}

// ---- dados ricos

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Extra {
    Poll { question: String, options: Vec<String>, selectable: u32, secret: Option<String> },
    Location {
        #[serde(serialize_with = "js_f64")]
        lat: f64,
        #[serde(serialize_with = "js_f64")]
        lng: f64,
        name: Option<String>,
        address: Option<String>,
        url: Option<String>,
        live: bool,
    },
    Event { name: String, description: Option<String>, start: Option<i64>, end: Option<i64>, place: Option<String>, link: Option<String>, canceled: bool },
    Invite {
        #[serde(rename = "groupJid")]
        group_jid: String,
        #[serde(rename = "groupName")]
        group_name: Option<String>,
        code: String,
        expiration: Option<i64>,
        caption: Option<String>,
    },
    Call(CallInfo),
}

impl Extra {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// `str` do text.ts: texto aparado, None se vazio.
fn s(v: Option<&str>) -> Option<String> {
    v.map(js_trim).filter(|x| !x.is_empty()).map(str::to_owned)
}

fn secret_of(c: &wa::Message) -> Option<&Vec<u8>> {
    c.message_context_info.as_option()?.message_secret.as_ref()
}

/// Dados ricos; None quando é só texto ou mídia. `secret` (enquete) vem do messageContextInfo de fora.
pub fn extract_extra(c: &wa::Message, secret: Option<&[u8]>) -> Option<Extra> {
    let t = content_type(c)?;
    Some(match t {
        "pollCreationMessage" | "pollCreationMessageV2" | "pollCreationMessageV3" => {
            let p = poll_creation(c, t)?;
            let options = p.options.iter().filter_map(|o| o.option_name.clone()).filter(|o| !o.is_empty()).collect();
            let secret = secret.or_else(|| secret_of(c).map(Vec::as_slice)).filter(|b| !b.is_empty()).map(b64);
            Extra::Poll { question: s(p.name.as_deref()).unwrap_or_else(|| "Enquete".into()), options, selectable: p.selectable_options_count.unwrap_or(0), secret }
        }
        "locationMessage" => {
            let l = c.location_message.as_option()?;
            let (lat, lng) = (l.degrees_latitude.filter(|x| x.is_finite())?, l.degrees_longitude.filter(|x| x.is_finite())?);
            Extra::Location { lat, lng, name: s(l.name.as_deref()), address: s(l.address.as_deref()), url: s(l.url.as_deref()), live: false }
        }
        "liveLocationMessage" => {
            let l = c.live_location_message.as_option()?;
            let (lat, lng) = (l.degrees_latitude.filter(|x| x.is_finite())?, l.degrees_longitude.filter(|x| x.is_finite())?);
            Extra::Location { lat, lng, name: None, address: None, url: None, live: true }
        }
        "eventMessage" => {
            let e = c.event_message.as_option()?;
            let loc = e.location.as_option();
            Extra::Event {
                name: s(e.name.as_deref()).unwrap_or_else(|| "Evento".into()),
                description: s(e.description.as_deref()),
                start: e.start_time.filter(|x| *x != 0).map(|x| x * 1000),
                end: e.end_time.filter(|x| *x != 0).map(|x| x * 1000),
                place: loc.and_then(|l| s(l.name.as_deref()).or_else(|| s(l.address.as_deref()))),
                link: s(e.join_link.as_deref()),
                canceled: e.is_canceled == Some(true),
            }
        }
        "groupInviteMessage" => {
            let g = c.group_invite_message.as_option()?;
            s(g.group_jid.as_deref())?;
            s(g.invite_code.as_deref())?;
            Extra::Invite {
                group_jid: g.group_jid.clone()?,
                group_name: s(g.group_name.as_deref()),
                code: g.invite_code.clone()?,
                expiration: g.invite_expiration.filter(|x| *x != 0).map(|x| x * 1000),
                caption: s(g.caption.as_deref()),
            }
        }
        "callLogMesssage" => Extra::Call(call_from_log(c.call_log_messsage.as_option()?)),
        _ => return None,
    })
}

/// Mudança de mensagens temporárias: segundos, 0 = desligou.
pub fn ephemeral_change(c: &wa::Message) -> Option<i64> {
    let p = c.protocol_message.as_option()?;
    if p.r#type != Some(m::protocol_message::Type::EPHEMERAL_SETTING) {
        return None;
    }
    Some(p.ephemeral_expiration.map(i64::from).unwrap_or(0))
}

#[derive(Clone, Debug, PartialEq)]
pub struct PinAction {
    pub id: String,
    pub pin: bool,
    pub seconds: i64,
}

/// Fixar/desafixar mensagem; o messageContextInfo vem do conteúdo ou, sem ele, da mensagem bruta.
pub fn extract_pin(c: &wa::Message, raw: Option<&wa::Message>) -> Option<PinAction> {
    let p = c.pin_in_chat_message.as_option()?;
    let id = p.key.as_option().and_then(key_id)?;
    let ctx = c.message_context_info.as_option().or_else(|| raw.and_then(|r| r.message_context_info.as_option()));
    let secs = ctx.and_then(|x| x.message_add_on_duration_in_secs).unwrap_or(0);
    Some(PinAction {
        id: id.to_owned(),
        pin: p.r#type == Some(m::pin_in_chat_message::Type::PIN_FOR_ALL),
        seconds: if secs == 0 { 7 * 86_400 } else { i64::from(secs) },
    })
}

/// Prazo das mensagens temporárias em palavras.
pub fn ephemeral_label(seconds: i64) -> String {
    if seconds >= 86_400 && seconds % 86_400 == 0 {
        let days = seconds / 86_400;
        return if days == 1 { "24 horas".into() } else { format!("{days} dias") };
    }
    if seconds >= 3600 { format!("{} horas", js_round(seconds as f64 / 3600.0)) } else { format!("{} minutos", js_round(seconds as f64 / 60.0)) }
}
