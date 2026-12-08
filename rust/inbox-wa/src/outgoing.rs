//! Montagem pura do que sai: conteúdo de mídia, citação, encaminhada, álbum, silêncio e QR.
//! Sem rede: cada função recebe dados prontos e devolve o protobuf ou a decisão.

use anyhow::{Result, bail};
use base64::Engine;
use inbox_core::inputs::MessageKeyRef;
use inbox_core::wa::{OutgoingFile, SendOptions};
use whatsapp_rust::download::MediaType as UploadKind;
use whatsapp_rust::protobuf::MessageField;
use whatsapp_rust::waproto::whatsapp as wa;

use crate::ingest::{MUTE_FOREVER, quote_text};

/// Tipo de mídia do álbum: só fotos (menos GIF e SVG) e vídeos MP4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlbumKind {
    Image,
    Video,
}

fn base_mime(mime: &str) -> &str {
    mime.split(';').next().unwrap_or("").trim()
}

pub fn album_kind(mime: &str) -> Option<AlbumKind> {
    let base = base_mime(mime);
    if base.starts_with("image/") && base != "image/gif" && base != "image/svg+xml" {
        Some(AlbumKind::Image)
    } else if base == "video/mp4" {
        Some(AlbumKind::Video)
    } else {
        None
    }
}

/// Contagens do cabeçalho do álbum (fotos, vídeos).
pub fn album_counts<'a>(mimes: impl IntoIterator<Item = &'a str>) -> Result<(u32, u32)> {
    let (mut images, mut videos) = (0u32, 0u32);
    for m in mimes {
        match album_kind(m) {
            Some(AlbumKind::Image) => images += 1,
            Some(AlbumKind::Video) => videos += 1,
            None => bail!("Álbum só leva fotos e vídeos."),
        }
    }
    if images + videos < 2 {
        bail!("Álbum precisa de pelo menos 2 fotos ou vídeos.");
    }
    Ok((images, videos))
}

/// Rótulo do envio no log de entregas (o mesmo do Node).
pub fn kind_label(file: &OutgoingFile) -> &'static str {
    let mime = file.mimetype.as_str();
    if file.sticker {
        "figurinha"
    } else if file.ptt {
        "voz"
    } else if mime.split('/').next() == Some("image") {
        "imagem"
    } else if mime.starts_with("video/") {
        "vídeo"
    } else if mime.starts_with("audio/") {
        "áudio"
    } else {
        "arquivo"
    }
}

/// Campo da mensagem que leva a mídia.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Sticker,
    Voice,
    Image,
    Video,
    Audio,
    Document,
}

/// O que o `fileContent` do Node decidia: campo, mimetype final e legenda.
#[derive(Clone, Debug, PartialEq)]
pub struct FileSpec {
    pub field: Field,
    pub mimetype: String,
    pub caption: Option<String>,
}

impl FileSpec {
    pub fn of(file: &OutgoingFile) -> Self {
        let caption = file.caption.as_deref().map(str::trim).filter(|c| !c.is_empty()).map(str::to_owned);
        let base = base_mime(&file.mimetype);
        let (field, mimetype, caption) = if file.sticker {
            (Field::Sticker, "image/webp".to_owned(), None)
        } else if file.ptt {
            (Field::Voice, "audio/ogg; codecs=opus".to_owned(), None)
        } else if album_kind(base) == Some(AlbumKind::Image) {
            (Field::Image, base.to_owned(), caption)
        } else if base == "video/mp4" {
            (Field::Video, base.to_owned(), caption)
        } else if base.starts_with("audio/") {
            (Field::Audio, base.to_owned(), None)
        } else {
            let mime = if base.is_empty() { "application/octet-stream" } else { base };
            (Field::Document, mime.to_owned(), caption)
        };
        FileSpec { field, mimetype, caption }
    }

    pub fn upload_kind(&self) -> UploadKind {
        match self.field {
            Field::Sticker => UploadKind::Sticker,
            Field::Voice | Field::Audio => UploadKind::Audio,
            Field::Image => UploadKind::Image,
            Field::Video => UploadKind::Video,
            Field::Document => UploadKind::Document,
        }
    }

    /// Visualização única só vale para foto, vídeo e voz.
    pub fn allows_view_once(&self) -> bool {
        matches!(self.field, Field::Image | Field::Video | Field::Voice)
    }
}

/// Resultado do upload cifrado, só com o que vai no protobuf.
#[derive(Clone, Debug, Default)]
pub struct Uploaded {
    pub url: String,
    pub direct_path: String,
    pub media_key: Vec<u8>,
    pub file_enc_sha256: Vec<u8>,
    pub file_sha256: Vec<u8>,
    pub file_length: u64,
    pub media_key_timestamp: i64,
    pub streaming_sidecar: Option<Vec<u8>>,
}

/// Mensagem de mídia pronta; `ctx` vai no `contextInfo` da própria mídia.
pub fn media_message(spec: &FileSpec, file: &OutgoingFile, up: Uploaded, ctx: Option<wa::ContextInfo>, view_once: bool) -> wa::Message {
    let ctx = ctx.map(MessageField::some).unwrap_or_default();
    let once = view_once.then_some(true);
    // Visualização única não leva miniatura: ela apareceria na bolha antes de abrir.
    let thumb = if view_once { None } else { file.thumbnail.clone() };
    let mut m = wa::Message::default();
    macro_rules! common {
        ($x:ident) => {{
            $x.url = Some(up.url);
            $x.direct_path = Some(up.direct_path);
            $x.media_key = Some(up.media_key);
            $x.file_enc_sha256 = Some(up.file_enc_sha256);
            $x.file_sha256 = Some(up.file_sha256);
            $x.file_length = Some(up.file_length);
            $x.media_key_timestamp = Some(up.media_key_timestamp);
            $x.mimetype = Some(spec.mimetype.clone());
            $x.context_info = ctx;
        }};
    }
    match spec.field {
        Field::Sticker => {
            let mut x = wa::message::StickerMessage::default();
            common!(x);
            m.sticker_message = MessageField::some(x);
        }
        Field::Voice | Field::Audio => {
            let mut x = wa::message::AudioMessage::default();
            x.streaming_sidecar = up.streaming_sidecar.clone();
            common!(x);
            if spec.field == Field::Voice {
                x.ptt = Some(true);
                x.seconds = file.seconds;
                x.waveform = file.waveform.clone().filter(|w| !w.is_empty());
                x.view_once = once;
            }
            m.audio_message = MessageField::some(x);
        }
        Field::Image => {
            let mut x = wa::message::ImageMessage::default();
            common!(x);
            x.caption = spec.caption.clone();
            x.view_once = once;
            x.width = file.width;
            x.height = file.height;
            x.jpeg_thumbnail = thumb.clone();
            m.image_message = MessageField::some(x);
        }
        Field::Video => {
            let mut x = wa::message::VideoMessage::default();
            x.streaming_sidecar = up.streaming_sidecar.clone();
            common!(x);
            x.caption = spec.caption.clone();
            x.view_once = once;
            x.width = file.width;
            x.height = file.height;
            x.jpeg_thumbnail = thumb.clone();
            x.seconds = file.seconds;
            m.video_message = MessageField::some(x);
        }
        Field::Document => {
            let mut x = wa::message::DocumentMessage::default();
            common!(x);
            x.caption = spec.caption.clone();
            x.file_name = Some(file.file_name.clone());
            x.title = Some(file.file_name.clone());
            m.document_message = MessageField::some(x);
        }
    }
    m
}

/// Embrulho de visualização única como o WhatsApp Web: voz em `V2Extension`, o resto em `V2`.
pub fn wrap_view_once(inner: wa::Message, voice: bool) -> wa::Message {
    let mut fp = wa::message::FutureProofMessage::default();
    fp.message = MessageField::some(inner);
    let mut m = wa::Message::default();
    if voice {
        m.view_once_message_v2_extension = MessageField::some(fp);
    } else {
        m.view_once_message_v2 = MessageField::some(fp);
    }
    m
}

/// `contextInfo` da citação (`quotedOption` do Node).
/// Mesma conversa: a chave usa o jid de destino; minha mensagem em grupo com LID: autor vai como meu LID.
pub fn quote_into(ctx: &mut wa::ContextInfo, jid: &str, quoted: &MessageKeyRef) {
    let remote = if quoted.chat_jid == jid { jid } else { quoted.raw_jid.as_str() };
    let my_lid = quoted.from_me && quoted.participant.as_deref().is_some_and(|p| p.ends_with("@lid"));
    let from_me = if my_lid { false } else { quoted.from_me };
    let mut q = wa::Message::default();
    q.conversation = Some(quote_text(&quoted.text, quoted.participant.as_deref(), quoted.from_me).to_owned());
    ctx.stanza_id = Some(quoted.id.clone());
    ctx.remote_jid = Some(remote.to_owned());
    // Baileys: participant = participant da chave, ou o remetente (eu ou o contato) em 1:1.
    ctx.participant = Some(match &quoted.participant {
        Some(p) => p.clone(),
        None if from_me => String::new(),
        None => remote.to_owned(),
    })
    .filter(|p| !p.is_empty());
    ctx.quoted_message = MessageField::some(q);
}

/// Selo "Encaminhada".
pub fn forward_into(ctx: &mut wa::ContextInfo, opts: &SendOptions) {
    if let Some(score) = opts.forwarding_score.filter(|s| *s > 0) {
        ctx.is_forwarded = Some(true);
        ctx.forwarding_score = Some(score);
    }
}

/// Citação + encaminhada + menções; None quando não há nada (texto simples vira `conversation`).
pub fn context_for(jid: &str, quoted: Option<&MessageKeyRef>, opts: &SendOptions, mentions: Vec<String>, mention_all: bool) -> Option<wa::ContextInfo> {
    let mut ctx = wa::ContextInfo::default();
    let mut any = false;
    if let Some(q) = quoted {
        quote_into(&mut ctx, jid, q);
        any = true;
    }
    if opts.forwarding_score.is_some_and(|s| s > 0) {
        forward_into(&mut ctx, opts);
        any = true;
    }
    if !mentions.is_empty() {
        ctx.mentioned_jid = mentions;
        any = true;
    }
    if mention_all {
        ctx.non_jid_mentions = Some(1);
        any = true;
    }
    any.then_some(ctx)
}

/// Texto: `conversation` puro ou `extendedTextMessage` quando há contexto ou prévia de link.
pub fn text_message(text: &str, ctx: Option<wa::ContextInfo>, preview: Option<&inbox_core::wa::LinkPreview>) -> wa::Message {
    let mut m = wa::Message::default();
    if ctx.is_none() && preview.is_none() {
        m.conversation = Some(text.to_owned());
        return m;
    }
    let mut x = wa::message::ExtendedTextMessage::default();
    x.text = Some(text.to_owned());
    if let Some(ctx) = ctx {
        x.context_info = MessageField::some(ctx);
    }
    if let Some(p) = preview {
        x.matched_text = Some(p.matched_text.clone());
        x.title = Some(p.title.clone());
        x.description = p.description.clone();
        x.jpeg_thumbnail = p.jpeg_thumbnail.clone();
        // Como o Baileys: o cartão sai sem tipo de prévia (NONE = 0).
        x.preview_type = Some(wa::message::extended_text_message::PreviewType::NONE.into());
    }
    m.extended_text_message = MessageField::some(x);
    m
}

/// Segredo da mensagem (enquete e álbum), no `messageContextInfo`.
pub fn with_secret(m: &mut wa::Message, secret: [u8; 32]) {
    let mut info = m.message_context_info.as_option().cloned().unwrap_or_default();
    info.message_secret = Some(secret.to_vec());
    m.message_context_info = MessageField::some(info);
}

/// Enquete como o Baileys: escolha única vai em V3; múltipla na versão original.
pub fn poll_message(question: &str, options: &[String], multiple: bool, secret: [u8; 32]) -> wa::Message {
    let mut p = wa::message::PollCreationMessage::default();
    p.name = Some(question.to_owned());
    p.options = options
        .iter()
        .map(|o| {
            let mut x = wa::message::poll_creation_message::Option::default();
            x.option_name = Some(o.clone());
            x
        })
        .collect();
    let count = if multiple { 0 } else { 1 };
    p.selectable_options_count = Some(count);
    let mut m = wa::Message::default();
    if count == 1 {
        m.poll_creation_message_v3 = MessageField::some(p);
    } else {
        m.poll_creation_message = MessageField::some(p);
    }
    with_secret(&mut m, secret);
    m
}

/// Cabeçalho do álbum com as contagens.
pub fn album_header(images: u32, videos: u32, secret: [u8; 32]) -> wa::Message {
    let mut a = wa::message::AlbumMessage::default();
    a.expected_image_count = Some(images);
    a.expected_video_count = Some(videos);
    let mut m = wa::Message::default();
    m.album_message = MessageField::some(a);
    with_secret(&mut m, secret);
    m
}

/// Mídia do álbum aponta para a chave do cabeçalho (`messageAssociation`) e leva o próprio
/// `messageSecret`, como o Baileys/WhatsApp Web; sem ele o celular mostrava as fotos soltas.
pub fn associate_album(m: &mut wa::Message, parent_remote: &str, parent_id: &str, secret: [u8; 32]) {
    let mut key = wa::MessageKey::default();
    key.remote_jid = Some(parent_remote.to_owned());
    key.id = Some(parent_id.to_owned());
    key.from_me = Some(true);
    let mut assoc = wa::MessageAssociation::default();
    assoc.association_type = Some(wa::message_association::AssociationType::MEDIA_ALBUM);
    assoc.parent_message_key = MessageField::some(key);
    let mut info = m.message_context_info.as_option().cloned().unwrap_or_default();
    info.message_association = MessageField::some(assoc);
    if info.message_secret.is_none() {
        info.message_secret = Some(secret.to_vec());
    }
    m.message_context_info = MessageField::some(info);
}

pub fn location_message(lat: f64, lng: f64, name: Option<&str>, address: Option<&str>) -> wa::Message {
    let mut l = wa::message::LocationMessage::default();
    l.degrees_latitude = Some(lat);
    l.degrees_longitude = Some(lng);
    l.name = name.map(str::to_owned);
    l.address = address.map(str::to_owned);
    let mut m = wa::Message::default();
    m.location_message = MessageField::some(l);
    m
}

/// Um cartão vai como `contactMessage`; vários, como `contactsArrayMessage` ("N contatos").
pub fn contacts_message(cards: &[(String, String)]) -> wa::Message {
    let card = |(name, vcard): &(String, String)| {
        let mut c = wa::message::ContactMessage::default();
        c.display_name = Some(name.clone());
        c.vcard = Some(vcard.clone());
        c
    };
    let mut m = wa::Message::default();
    if let [one] = cards {
        m.contact_message = MessageField::some(card(one));
    } else {
        let mut a = wa::message::ContactsArrayMessage::default();
        a.display_name = Some(format!("{} contatos", cards.len()));
        a.contacts = cards.iter().map(card).collect();
        m.contacts_array_message = MessageField::some(a);
    }
    m
}

/// Chave de uma mensagem guardada, no formato do WhatsApp (`keyOf` do Node).
pub fn key_of(r: &MessageKeyRef) -> wa::MessageKey {
    let mut k = wa::MessageKey::default();
    k.remote_jid = Some(r.raw_jid.clone());
    k.id = Some(r.id.clone());
    k.from_me = Some(r.from_me);
    k.participant = r.participant.clone();
    k
}

/// Silêncio enviado ao celular.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mute {
    Off,
    Forever,
    Until(i64),
}

pub fn mute_of(until: Option<i64>) -> Mute {
    match until {
        None => Mute::Off,
        Some(u) if u >= MUTE_FOREVER => Mute::Forever,
        Some(u) => Mute::Until(u),
    }
}

/// Fixar mensagem: o WhatsApp só aceita 24 h, 7 dias ou 30 dias; arredonda para o mais próximo acima.
pub fn pin_duration(seconds: i64) -> whatsapp_rust::PinDuration {
    use whatsapp_rust::PinDuration::*;
    if seconds <= 86_400 {
        Hours24
    } else if seconds <= 7 * 86_400 {
        Days7
    } else {
        Days30
    }
}

/// QR do pareamento como data URL (SVG), para a tela.
pub fn qr_data_url(code: &str) -> Result<String> {
    use qrcodegen::{QrCode, QrCodeEcc};
    let qr = QrCode::encode_text(code, QrCodeEcc::Medium).map_err(|e| anyhow::anyhow!("QR inválido: {e:?}"))?;
    let border = 1;
    let size = qr.size() + border * 2;
    let mut path = String::new();
    for y in 0..qr.size() {
        for x in 0..qr.size() {
            if qr.get_module(x, y) {
                path.push_str(&format!("M{},{}h1v1h-1z", x + border, y + border));
            }
        }
    }
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {size} {size}\" width=\"280\" height=\"280\" shape-rendering=\"crispEdges\"><rect width=\"100%\" height=\"100%\" fill=\"#FFFFFF\"/><path d=\"{path}\" fill=\"#000000\"/></svg>"
    );
    Ok(format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(mime: &str) -> OutgoingFile {
        OutgoingFile { mimetype: mime.into(), file_name: "a.bin".into(), caption: Some("  oi  ".into()), ..Default::default() }
    }

    fn key(chat: &str, raw: &str, from_me: bool, participant: Option<&str>, text: &str) -> MessageKeyRef {
        MessageKeyRef { chat_jid: chat.into(), id: "ID1".into(), raw_jid: raw.into(), from_me, participant: participant.map(Into::into), text: text.into(), at: 0 }
    }

    #[test]
    fn album_conta_e_recusa() {
        assert_eq!(album_counts(["image/jpeg", "video/mp4", "image/png"]).unwrap(), (2, 1));
        assert_eq!(album_counts(["image/jpeg"]).unwrap_err().to_string(), "Álbum precisa de pelo menos 2 fotos ou vídeos.");
        assert_eq!(album_counts(["image/jpeg", "image/gif"]).unwrap_err().to_string(), "Álbum só leva fotos e vídeos.");
        assert_eq!(album_kind("video/quicktime"), None);
        assert_eq!(album_kind("image/svg+xml"), None);
    }

    #[test]
    fn rotulos_e_conteudo_como_o_node() {
        let mut f = file("image/jpeg");
        assert_eq!(kind_label(&f), "imagem");
        let s = FileSpec::of(&f);
        assert_eq!((s.field, s.mimetype.as_str(), s.caption.as_deref()), (Field::Image, "image/jpeg", Some("oi")));
        f.ptt = true;
        assert_eq!(kind_label(&f), "voz");
        assert_eq!(FileSpec::of(&f).mimetype, "audio/ogg; codecs=opus");
        assert!(FileSpec::of(&f).allows_view_once());
        let gif = FileSpec::of(&file("image/gif"));
        assert_eq!((gif.field, kind_label(&file("image/gif"))), (Field::Document, "imagem"));
        let mov = FileSpec::of(&file("video/quicktime; x=1"));
        assert_eq!((mov.field, mov.mimetype.as_str()), (Field::Document, "video/quicktime"));
        assert_eq!(FileSpec::of(&file("audio/mpeg")).field, Field::Audio);
        assert!(!FileSpec::of(&file("audio/mpeg")).allows_view_once());
        assert_eq!(FileSpec::of(&file("")).mimetype, "application/octet-stream");
        let mut st = file("image/png");
        st.sticker = true;
        assert_eq!((kind_label(&st), FileSpec::of(&st).mimetype.as_str()), ("figurinha", "image/webp"));
    }

    #[test]
    fn midia_leva_upload_legenda_e_visualizacao_unica() {
        let f = file("video/mp4");
        let spec = FileSpec::of(&f);
        let up = Uploaded { url: "u".into(), direct_path: "/d".into(), media_key: vec![1; 32], file_length: 9, streaming_sidecar: Some(vec![7]), ..Default::default() };
        let m = wrap_view_once(media_message(&spec, &f, up, None, true), false);
        let v = m.view_once_message_v2.as_option().unwrap().message.as_option().unwrap().video_message.as_option().unwrap();
        assert_eq!((v.direct_path.as_deref(), v.caption.as_deref(), v.view_once, v.file_length), (Some("/d"), Some("oi"), Some(true), Some(9)));
        assert_eq!(v.streaming_sidecar.as_deref(), Some(&[7u8][..]));
        let mut voz = file("audio/ogg");
        voz.ptt = true;
        voz.seconds = Some(4);
        voz.waveform = Some(vec![]);
        let w = wrap_view_once(media_message(&FileSpec::of(&voz), &voz, Uploaded::default(), None, true), true);
        let a = w.view_once_message_v2_extension.as_option().unwrap().message.as_option().unwrap().audio_message.as_option().unwrap();
        assert_eq!((a.ptt, a.seconds, a.waveform.as_ref()), (Some(true), Some(4), None));
    }

    #[test]
    fn foto_e_video_levam_previa() {
        let mut foto = file("image/jpeg");
        (foto.width, foto.height, foto.thumbnail) = (Some(4000), Some(3000), Some(vec![0xFF, 0xD8]));
        let m = media_message(&FileSpec::of(&foto), &foto, Uploaded::default(), None, false);
        let i = m.image_message.as_option().unwrap();
        assert_eq!((i.width, i.height, i.jpeg_thumbnail.as_deref()), (Some(4000), Some(3000), Some(&[0xFF, 0xD8][..])));
        let mut video = file("video/mp4");
        (video.width, video.height, video.thumbnail, video.seconds) = (Some(1920), Some(1080), Some(vec![1]), Some(12));
        let m = media_message(&FileSpec::of(&video), &video, Uploaded::default(), None, false);
        let v = m.video_message.as_option().unwrap();
        assert_eq!((v.width, v.height, v.jpeg_thumbnail.as_deref(), v.seconds), (Some(1920), Some(1080), Some(&[1u8][..]), Some(12)));
        // Sem prévia (MCP, encaminhar): campos vazios, como antes.
        let sem = file("image/png");
        let m = media_message(&FileSpec::of(&sem), &sem, Uploaded::default(), None, false);
        let i = m.image_message.as_option().unwrap();
        assert_eq!((i.width, i.jpeg_thumbnail.as_deref()), (None, None));
        let m = media_message(&FileSpec::of(&foto), &foto, Uploaded::default(), None, true);
        let i = m.image_message.as_option().unwrap();
        assert_eq!((i.width, i.jpeg_thumbnail.as_deref()), (Some(4000), None));
    }

    #[test]
    fn citacao_segue_quoted_option() {
        // Mesma conversa: chave usa o jid de destino, não o LID cru.
        let mut c = wa::ContextInfo::default();
        quote_into(&mut c, "5511@s.whatsapp.net", &key("5511@s.whatsapp.net", "99@lid", false, None, "olá"));
        assert_eq!((c.remote_jid.as_deref(), c.stanza_id.as_deref(), c.participant.as_deref()), (Some("5511@s.whatsapp.net"), Some("ID1"), Some("5511@s.whatsapp.net")));
        assert_eq!(c.quoted_message.as_option().unwrap().conversation.as_deref(), Some("olá"));
        // Grupo: tira o "Nome: " da frente e mantém o participante.
        let mut g = wa::ContextInfo::default();
        quote_into(&mut g, "1@g.us", &key("1@g.us", "1@g.us", false, Some("7@lid"), "Ana: bom dia"));
        assert_eq!((g.participant.as_deref(), g.quoted_message.as_option().unwrap().conversation.as_deref()), (Some("7@lid"), Some("bom dia")));
        // Outra conversa: usa o jid cru.
        let mut o = wa::ContextInfo::default();
        quote_into(&mut o, "x@s.whatsapp.net", &key("y@s.whatsapp.net", "y@lid", true, None, "t"));
        assert_eq!((o.remote_jid.as_deref(), o.participant), (Some("y@lid"), None));
    }

    #[test]
    fn contexto_so_quando_precisa() {
        let opts = SendOptions { forwarding_score: Some(5), ..Default::default() };
        assert!(context_for("a@s.whatsapp.net", None, &SendOptions::default(), vec![], false).is_none());
        let c = context_for("a@s.whatsapp.net", None, &opts, vec!["b@s.whatsapp.net".into()], true).unwrap();
        assert_eq!((c.is_forwarded, c.forwarding_score, c.non_jid_mentions, c.mentioned_jid.len()), (Some(true), Some(5), Some(1), 1));
        let t = text_message("oi", None, None);
        assert_eq!(t.conversation.as_deref(), Some("oi"));
        let e = text_message("oi", Some(c), None);
        assert_eq!(e.extended_text_message.as_option().unwrap().text.as_deref(), Some("oi"));
    }

    #[test]
    fn enquete_album_e_cartoes() {
        let p = poll_message("Q?", &["a".into(), "b".into()], false, [3; 32]);
        assert_eq!(p.poll_creation_message_v3.as_option().unwrap().selectable_options_count, Some(1));
        assert_eq!(p.message_context_info.as_option().unwrap().message_secret.as_deref(), Some(&[3u8; 32][..]));
        let pm = poll_message("Q?", &["a".into()], true, [3; 32]);
        assert_eq!(pm.poll_creation_message.as_option().unwrap().options[0].option_name.as_deref(), Some("a"));
        let h = album_header(2, 1, [1; 32]);
        assert_eq!(h.album_message.as_option().unwrap().expected_image_count, Some(2));
        let mut m = text_message("x", None, None);
        associate_album(&mut m, "a@s.whatsapp.net", "P1", [9; 32]);
        assert_eq!(m.message_context_info.as_option().unwrap().message_secret.as_deref(), Some(&[9u8; 32][..]));
        let a = m.message_context_info.as_option().unwrap().message_association.as_option().unwrap();
        assert_eq!(a.association_type, Some(wa::message_association::AssociationType::MEDIA_ALBUM));
        assert_eq!(a.parent_message_key.as_option().unwrap().id.as_deref(), Some("P1"));
        let one = contacts_message(&[("Ana".into(), "V".into())]);
        assert!(one.contact_message.is_set());
        let two = contacts_message(&[("Ana".into(), "V".into()), ("Bia".into(), "W".into())]);
        assert_eq!(two.contacts_array_message.as_option().unwrap().display_name.as_deref(), Some("2 contatos"));
    }

    #[test]
    fn silencio_fixar_e_qr() {
        assert_eq!(mute_of(None), Mute::Off);
        assert_eq!(mute_of(Some(MUTE_FOREVER)), Mute::Forever);
        assert_eq!(mute_of(Some(5)), Mute::Until(5));
        assert_eq!(pin_duration(86_400), whatsapp_rust::PinDuration::Hours24);
        assert_eq!(pin_duration(604_800), whatsapp_rust::PinDuration::Days7);
        assert_eq!(pin_duration(2_592_000), whatsapp_rust::PinDuration::Days30);
        assert!(qr_data_url("2@abc,def").unwrap().starts_with("data:image/svg+xml;base64,"));
    }
}
