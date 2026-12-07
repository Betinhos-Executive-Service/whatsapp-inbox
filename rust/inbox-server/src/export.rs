//! Exportar conversa no formato do WhatsApp ("dd/mm/aaaa HH:mm - Nome: texto"), com ou sem a mídia anexada
//! (porta de `server/export.ts` e do `exportChat` de `server/app.ts`).
//!
//! Função de alto nível, para o chamador (dentro de `spawn_blocking`):
//! `export_chat(chat_name, &rows, with_media, now_ms, read_media) -> ExportFile`
//! - `read_media(id)` devolve os bytes da mídia da mensagem (cache ou WhatsApp) ou `None` se expirou.
//! - `ExportFile { file_name, content_type, bytes }`; o cabeçalho da rota é
//!   `content-type: {content_type}`, `content-disposition: {content_disposition(file_name)}`,
//!   `content-length: bytes.len()` e `cache-control: no-store`.
//!
//! Limitação: o fuso America/Sao_Paulo é aplicado como -03:00 fixo (sem horário de verão). O TS usa `Intl`
//! com a zona real, então mensagens anteriores a fev/2019 (quando ainda havia horário de verão) podem sair
//! com uma hora de diferença.

use std::collections::HashMap;
use std::sync::LazyLock;

use inbox_core::inputs::{ExportMedia, ExportRow};
use regex::Regex;
use serde_json::Value;

use crate::zip::{civil_br, zip_sync};

/// Anexo que entra no zip: id da mensagem e nome do arquivo dentro do zip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExportAttachment {
    pub id: String,
    pub name: String,
}

/// Arquivo pronto para responder à rota de export.
#[derive(Clone, Debug)]
pub(crate) struct ExportFile {
    pub file_name: String,
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
}

/// `dd/mm/aaaa HH:mm` em America/Sao_Paulo.
pub(crate) fn stamp_of(ms: i64) -> String {
    let (y, mo, d, h, mi, _) = civil_br(ms);
    format!("{d:02}/{mo:02}/{y:04} {h:02}:{mi:02}")
}

/// `aaaammdd` em America/Sao_Paulo.
fn day_key(ms: i64) -> String {
    let (y, mo, d, ..) = civil_br(ms);
    format!("{y:04}{mo:02}{d:02}")
}

fn ext_of_mime(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "video/mp4" => ".mp4",
        "video/3gpp" => ".3gp",
        "audio/ogg" => ".opus",
        "audio/mpeg" => ".mp3",
        "audio/mp4" => ".m4a",
        "audio/aac" => ".aac",
        "application/pdf" => ".pdf",
        _ => return None,
    })
}

/// Nome original do arquivo da mídia (vazio ou nulo = sem nome, como o `falsy` do JS).
fn media_file_name(media: &ExportMedia) -> Option<&str> {
    match &media.file_name {
        Value::String(s) if !s.is_empty() => Some(s),
        _ => None,
    }
}

fn prefix_of(media: &ExportMedia) -> &'static str {
    match media.kind.as_str() {
        "image" => "IMG",
        "video" => "VID",
        "sticker" => "STK",
        "audio" if media.mimetype.starts_with("audio/ogg") => "PTT",
        "audio" => "AUD",
        _ => "DOC",
    }
}

/// `trim()` do JS: espaço em branco do JS (inclui U+FEFF, não inclui U+0085).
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

static INVALID_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"[<>:"/\\|?*\x00-\x1f]"#).unwrap());
static TRAILING_DOTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[. ]+$").unwrap());
static HAS_EXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.[a-z0-9]{1,5}$").unwrap());
static CAPTION_LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[[^\]]+\]\s*").unwrap());

/// Nome válido num zip e no Windows.
fn clean_name(name: &str) -> String {
    let replaced = INVALID_NAME.replace_all(name, "_");
    let stripped = TRAILING_DOTS.replace(&replaced, "");
    let cut = slice_utf16(js_trim(&stripped), 120);
    if cut.is_empty() { "arquivo".to_string() } else { cut.to_string() }
}

/// Nomes dos anexos como o WhatsApp exporta: `IMG-aaaammdd-WA0001.jpg`, contando por dia e por tipo.
/// Documentos mantêm o nome original (com prefixo de ordem para não colidir).
pub(crate) fn attachment_names(rows: &[ExportRow]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut counters: HashMap<String, u32> = HashMap::new();
    for r in rows {
        let Some(media) = &r.media else { continue };
        if r.deleted {
            continue;
        }
        let prefix = prefix_of(media);
        let key = format!("{prefix}-{}", day_key(r.at));
        let n = counters.entry(key.clone()).or_insert(0);
        *n += 1;
        let seq = format!("WA{:04}", *n);
        let base = media.mimetype.split(';').next().unwrap_or("");
        let file_name = media_file_name(media);
        let ext = match ext_of_mime(base) {
            Some(e) => e.to_string(),
            None => match file_name {
                Some(f) if HAS_EXT.is_match(f) => f[f.rfind('.').unwrap_or(0)..].to_lowercase(),
                _ => String::new(),
            },
        };
        let name = match file_name {
            Some(f) if prefix == "DOC" => format!("{key}-{seq}-{}", clean_name(f)),
            _ => format!("{key}-{seq}{ext}"),
        };
        out.insert(r.id.clone(), name);
    }
    out
}

/// Legenda da mídia: o texto sem o rótulo "[Imagem]" e sem o nome do arquivo.
pub(crate) fn caption_of(r: &ExportRow) -> String {
    let Some(media) = &r.media else { return r.text.clone() };
    let mut caption = CAPTION_LABEL.replace(&r.text, "").into_owned();
    if let Some(f) = media_file_name(media)
        && caption.starts_with(f)
    {
        caption = js_trim(&caption[f.len()..]).to_string();
    }
    js_trim(&caption).to_string()
}

/// Texto do export e a lista de anexos que entram no zip (só os disponíveis).
/// `chat_name` é o autor das mensagens recebidas em conversa individual. Com mídia, cada anexo vira
/// "NOME (arquivo anexado)" (ou "<Arquivo de mídia indisponível>" se `available` disser que não há arquivo);
/// sem mídia, "<Arquivo de mídia oculto>".
pub(crate) fn render_export(rows: &[ExportRow], chat_name: &str, with_media: bool, available: &dyn Fn(&str) -> bool) -> (String, Vec<ExportAttachment>) {
    let names = if with_media { attachment_names(rows) } else { HashMap::new() };
    let mut attachments = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for r in rows {
        let stamp = stamp_of(r.at);
        if r.kind == "system" || r.kind == "call" {
            lines.push(format!("{stamp} - {}", r.text));
            continue;
        }
        let who = if r.from_me { "Você" } else { r.author.as_deref().unwrap_or(chat_name) };
        if r.deleted {
            lines.push(format!("{stamp} - {who}: Mensagem apagada"));
            continue;
        }
        if r.media.is_some() {
            let name = names.get(&r.id);
            let ok = name.is_some() && available(&r.id);
            let body = if !with_media {
                "<Arquivo de mídia oculto>".to_string()
            } else if ok {
                format!("{} (arquivo anexado)", name.map(String::as_str).unwrap_or_default())
            } else {
                "<Arquivo de mídia indisponível>".to_string()
            };
            if let (true, Some(name)) = (ok, name) {
                attachments.push(ExportAttachment { id: r.id.clone(), name: name.clone() });
            }
            // Legenda (ou nome do documento) na linha seguinte, como o WhatsApp.
            let caption = caption_of(r);
            lines.push(if caption.is_empty() { format!("{stamp} - {who}: {body}") } else { format!("{stamp} - {who}: {body}\n{caption}") });
            continue;
        }
        lines.push(format!("{stamp} - {who}: {}", r.text));
    }
    let mut text = lines.join("\n");
    if !lines.is_empty() {
        text.push('\n');
    }
    (text, attachments)
}

/// Nome do arquivo exportado, como o celular: "Conversa do WhatsApp com Fulano".
pub(crate) fn export_file_name(chat_name: &str, with_media: bool) -> String {
    format!("{}.{}", clean_name(&format!("Conversa do WhatsApp com {chat_name}")), if with_media { "zip" } else { "txt" })
}

/// `encodeURIComponent` do JS.
pub(crate) fn encode_uri_component(s: &str) -> String {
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

/// Valor do cabeçalho `content-disposition` da rota de export (`filename` ASCII e `filename*` UTF-8).
pub(crate) fn content_disposition(file_name: &str) -> String {
    // No JS o replace é por code unit UTF-16: caractere fora do BMP vira dois "_".
    let mut ascii = String::new();
    for c in file_name.chars() {
        if (' '..='~').contains(&c) {
            ascii.push(if c == '"' { '\'' } else { c });
        } else {
            for _ in 0..c.len_utf16() {
                ascii.push('_');
            }
        }
    }
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{}", encode_uri_component(file_name))
}

/// Gera o export da conversa: `.txt` sem mídia, ou `.zip` com o texto e os anexos disponíveis.
/// `now_ms` vira a data/hora das entradas do zip.
pub(crate) fn export_chat(chat_name: &str, rows: &[ExportRow], with_media: bool, now_ms: i64, read_media: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> ExportFile {
    let file_name = export_file_name(chat_name, with_media);
    if !with_media {
        let (text, _) = render_export(rows, chat_name, false, &|_| true);
        return ExportFile { file_name, content_type: "text/plain; charset=utf-8", bytes: text.into_bytes() };
    }
    // Mídia do cache (ou baixada do WhatsApp); a que expirou fica marcada no texto em vez de derrubar o export.
    let mut loaded: HashMap<String, Vec<u8>> = HashMap::new();
    for r in rows {
        if r.media.is_none() || r.deleted {
            continue;
        }
        if let Some(body) = read_media(&r.id) {
            loaded.insert(r.id.clone(), body);
        }
    }
    let (text, attachments) = render_export(rows, chat_name, true, &|id| loaded.contains_key(id));
    let txt_name = file_name.strip_suffix(".zip").map_or(file_name.clone(), |s| format!("{s}.txt"));
    let mut entries: Vec<(String, Vec<u8>)> = vec![(txt_name, text.into_bytes())];
    for a in attachments {
        let data = loaded.remove(&a.id).unwrap_or_default();
        entries.push((a.name, data));
    }
    ExportFile { file_name, content_type: "application/zip", bytes: zip_sync(&entries, now_ms) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip::unzip_sync;

    // 2026-10-09 11:30:20 UTC = 08:30:20 em Brasília.
    const T: i64 = 1_791_545_420_000;

    fn row(id: &str, at: i64, text: &str) -> ExportRow {
        ExportRow { id: id.into(), at, from_me: false, author: None, text: text.into(), kind: "text".into(), media: None, deleted: false }
    }

    fn media(kind: &str, mime: &str, file: Option<&str>) -> Option<ExportMedia> {
        Some(ExportMedia { kind: kind.into(), mimetype: mime.into(), file_name: file.map_or(Value::Null, |f| Value::String(f.into())) })
    }

    #[test]
    fn carimbo_de_data() {
        assert_eq!(stamp_of(T), "09/10/2026 08:30");
        // 02:00 UTC de 1/1/2024 = 23:00 de 31/12/2023.
        assert_eq!(stamp_of(1_704_074_400_000), "31/12/2023 23:00");
        assert_eq!(stamp_of(1_704_078_000_000), "01/01/2024 00:00");
    }

    #[test]
    fn nomes_de_arquivo() {
        assert_eq!(export_file_name("Fulano", false), "Conversa do WhatsApp com Fulano.txt");
        assert_eq!(export_file_name("A/B: C?", true), "Conversa do WhatsApp com A_B_ C_.zip");
        assert_eq!(export_file_name("Fim..  ", true), "Conversa do WhatsApp com Fim.zip");
        assert_eq!(clean_name(""), "arquivo");
        assert_eq!(clean_name(&"x".repeat(300)).len(), 120);
    }

    #[test]
    fn anexos_contados_por_dia_e_tipo() {
        let mut a = row("1", T, "[Imagem]");
        a.media = media("image", "image/jpeg", None);
        let mut b = row("2", T + 1000, "[Imagem]");
        b.media = media("image", "image/jpeg", None);
        let mut c = row("3", T, "[Documento] Contrato.PDF");
        c.media = media("document", "application/octet-stream", Some("Contrato.PDF"));
        let mut d = row("4", T, "[Áudio]");
        d.media = media("audio", "audio/ogg; codecs=opus", None);
        let mut e = row("5", T, "apagada");
        e.media = media("image", "image/png", None);
        e.deleted = true;
        let names = attachment_names(&[a, b, c, d, e]);
        assert_eq!(names["1"], "IMG-20261009-WA0001.jpg");
        assert_eq!(names["2"], "IMG-20261009-WA0002.jpg");
        assert_eq!(names["3"], "DOC-20261009-WA0001-Contrato.PDF");
        assert_eq!(names["4"], "PTT-20261009-WA0001.opus");
        assert!(!names.contains_key("5"));
    }

    #[test]
    fn legenda() {
        let mut r = row("1", T, "[Documento] Contrato.pdf  Segue o contrato");
        r.media = media("document", "application/pdf", Some("Contrato.pdf"));
        assert_eq!(caption_of(&r), "Segue o contrato");
        r.text = "[Imagem] Olha isso".into();
        r.media = media("image", "image/jpeg", None);
        assert_eq!(caption_of(&r), "Olha isso");
        assert_eq!(caption_of(&row("2", T, "oi")), "oi");
    }

    #[test]
    fn texto_do_export() {
        let mut sys = row("0", T, "As mensagens são protegidas.");
        sys.kind = "system".into();
        let mut mine = row("1", T, "Bom dia");
        mine.from_me = true;
        let mut img = row("2", T + 60_000, "[Imagem] Olha");
        img.media = media("image", "image/jpeg", None);
        let mut gone = row("3", T + 120_000, "x");
        gone.author = Some("Ana".into());
        gone.deleted = true;
        let rows = [sys, mine, img, gone];
        let (text, att) = render_export(&rows, "Cliente", true, &|_| true);
        assert_eq!(
            text,
            "09/10/2026 08:30 - As mensagens são protegidas.\n09/10/2026 08:30 - Você: Bom dia\n09/10/2026 08:31 - Cliente: IMG-20261009-WA0001.jpg (arquivo anexado)\nOlha\n09/10/2026 08:32 - Ana: Mensagem apagada\n"
        );
        assert_eq!(att, vec![ExportAttachment { id: "2".into(), name: "IMG-20261009-WA0001.jpg".into() }]);
        let (oculto, att) = render_export(&rows, "Cliente", false, &|_| true);
        assert!(oculto.contains("Cliente: <Arquivo de mídia oculto>\nOlha"));
        assert!(att.is_empty());
        let (falta, att) = render_export(&rows, "Cliente", true, &|_| false);
        assert!(falta.contains("<Arquivo de mídia indisponível>"));
        assert!(att.is_empty());
        assert_eq!(render_export(&[], "X", false, &|_| true).0, "");
    }

    #[test]
    fn cabecalho_content_disposition() {
        assert_eq!(content_disposition("Conversa com João.txt"), "attachment; filename=\"Conversa com Jo_o.txt\"; filename*=UTF-8''Conversa%20com%20Jo%C3%A3o.txt");
        assert_eq!(content_disposition("a\"b😀"), "attachment; filename=\"a'b__\"; filename*=UTF-8''a%22b%F0%9F%98%80");
    }

    #[test]
    fn export_com_zip_e_sem_midia() {
        let mut img = row("2", T, "[Imagem] Olha");
        img.media = media("image", "image/jpeg", None);
        let mut exp = row("3", T, "[Imagem]");
        exp.media = media("image", "image/jpeg", None);
        let rows = [row("1", T, "oi"), img, exp];
        let txt = export_chat("Fulano", &rows, false, T, &mut |_| None);
        assert_eq!((txt.file_name.as_str(), txt.content_type), ("Conversa do WhatsApp com Fulano.txt", "text/plain; charset=utf-8"));
        let zip = export_chat("Fulano", &rows, true, T, &mut |id| (id == "2").then(|| vec![1, 2, 3]));
        assert_eq!((zip.file_name.as_str(), zip.content_type), ("Conversa do WhatsApp com Fulano.zip", "application/zip"));
        let files = unzip_sync(&zip.bytes);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].0, "Conversa do WhatsApp com Fulano.txt");
        assert_eq!(files[1], ("IMG-20261009-WA0001.jpg".to_string(), vec![1, 2, 3]));
        let texto = String::from_utf8(files[0].1.clone()).unwrap();
        assert!(texto.contains("IMG-20261009-WA0001.jpg (arquivo anexado)\nOlha"));
        assert!(texto.contains("<Arquivo de mídia indisponível>"));
    }
}
