//! Mídia do WhatsApp em disco, porte de `server/media.ts` e `server/mime.ts`: baixa e decifra uma vez
//! (HKDF + AES-256-CBC + HMAC), guarda em `data/media` e serve do disco nas próximas aberturas.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use aes::Aes256;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockDecryptMut, KeyIvInit};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use inbox_core::wa::{MediaRef, MediaType, WaClient};
use sha2::{Digest, Sha256};

const HOST: &str = "https://mmg.whatsapp.net";
pub const NO_MEDIA: &str = "Esta mensagem não tem mídia salva. Mídias recebidas antes desta versão não podem ser abertas.";

fn ext_of(mimetype: &str) -> &'static str {
    match mimetype.split(';').next().unwrap_or("") {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "video/mp4" => "mp4",
        "audio/ogg" => "ogg",
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        "audio/webm" => "webm",
        "image/gif" => "gif",
        "video/webm" => "webm",
        "application/pdf" => "pdf",
        _ => "bin",
    }
}

/// Tipo de uma mídia dentro de um álbum (só foto e vídeo entram).
pub fn album_kind(mimetype: &str) -> Option<&'static str> {
    let base = inbox_core::js::js_trim(mimetype.split(';').next().unwrap_or("")).to_lowercase();
    if base.starts_with("image/") && base != "image/gif" && base != "image/svg+xml" {
        return Some("image");
    }
    (base == "video/mp4").then_some("video")
}

pub fn media_file(dir: &Path, chat_jid: &str, id: &str, mimetype: &str) -> PathBuf {
    let hash = Sha256::digest(format!("{chat_jid}|{id}").as_bytes());
    let name: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    dir.join(format!("{}.{}", &name[..32], ext_of(mimetype)))
}

/// Guarda no disco a mídia que o próprio app enviou: abrir depois não baixa de novo.
pub async fn cache_media(dir: &Path, chat_jid: &str, id: &str, mimetype: &str, body: &[u8]) -> std::io::Result<()> {
    let file = media_file(dir, chat_jid, id, mimetype);
    write_atomic(&file, body).await
}

async fn write_atomic(file: &Path, body: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let part = PathBuf::from(format!("{}.part", file.display()));
    tokio::fs::write(&part, body).await?;
    tokio::fs::rename(&part, file).await
}

pub struct Loaded {
    pub file: PathBuf,
    pub mimetype: String,
    pub file_name: Option<String>,
}

impl Loaded {
    pub async fn bytes(&self) -> std::io::Result<Vec<u8>> {
        tokio::fs::read(&self.file).await
    }
}

/// O servidor de mídia respondeu com este status (404/410 = arquivo já saiu de lá).
#[derive(Debug)]
pub struct MediaStatus(pub u16);

impl std::fmt::Display for MediaStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Falha ao baixar a mídia (status {})", self.0)
    }
}
impl std::error::Error for MediaStatus {}

pub fn is_expired(e: &anyhow::Error) -> bool {
    e.downcast_ref::<MediaStatus>().is_some_and(|s| s.0 == 404 || s.0 == 410)
}

#[derive(Default)]
pub struct MediaStore {
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl MediaStore {
    /// Baixa uma vez por mídia (as chamadas simultâneas esperam e leem do disco). `recover` pede o reenvio ao celular.
    pub async fn load(&self, dir: &Path, wa: &Arc<dyn WaClient>, chat_jid: &str, id: &str, ref_json: &str, recover: bool) -> anyhow::Result<Loaded> {
        let r: MediaRef = serde_json::from_str(ref_json)?;
        let file = media_file(dir, chat_jid, id, &r.mimetype);
        let loaded = |file: PathBuf, r: &MediaRef| Loaded { file, mimetype: r.mimetype.clone(), file_name: r.file_name.clone() };
        if tokio::fs::metadata(&file).await.is_ok() {
            return Ok(loaded(file, &r));
        }
        let key = format!("{}|{chat_jid}|{id}", dir.display());
        let lock = self.locks.lock().unwrap().entry(key.clone()).or_default().clone();
        let guard = lock.lock().await;
        let result = async {
            if tokio::fs::metadata(&file).await.is_ok() {
                return Ok(());
            }
            let body = match download(r.clone()).await {
                Ok(b) => b,
                Err(e) if recover && is_expired(&e) => {
                    let fresh = wa.reupload_media(chat_jid, id, &r).await?;
                    let mut again = r.clone();
                    again.direct_path = Some(fresh.direct_path);
                    again.url = Some(fresh.url);
                    download(again).await?
                }
                Err(e) => return Err(e),
            };
            write_atomic(&file, &body).await?;
            Ok::<(), anyhow::Error>(())
        }
        .await;
        drop(guard);
        let mut locks = self.locks.lock().unwrap();
        if locks.get(&key).is_some_and(|l| Arc::strong_count(l) <= 2) {
            locks.remove(&key);
        }
        result?;
        Ok(loaded(file, &r))
    }
}

fn info_of(kind: MediaType) -> &'static str {
    match kind {
        MediaType::Image | MediaType::Sticker => "WhatsApp Image Keys",
        MediaType::Video => "WhatsApp Video Keys",
        MediaType::Audio => "WhatsApp Audio Keys",
        MediaType::Document => "WhatsApp Document Keys",
    }
}

async fn download(r: MediaRef) -> anyhow::Result<Vec<u8>> {
    tokio::task::spawn_blocking(move || download_sync(&r)).await?
}

fn download_sync(r: &MediaRef) -> anyhow::Result<Vec<u8>> {
    let url = match (&r.url, &r.direct_path) {
        (Some(u), _) if u.starts_with(&format!("{HOST}/")) => u.clone(),
        // O caminho vem da mensagem (quem enviou controla): sem "/" no início, "@host" ou ".host" trocariam o servidor.
        (_, Some(p)) if p.starts_with('/') => format!("{HOST}{p}"),
        _ => anyhow::bail!("A mídia não tem endereço de download."),
    };
    // Um agente só: reaproveita as conexões com o CDN do WhatsApp entre downloads.
    static AGENT: std::sync::LazyLock<ureq::Agent> = std::sync::LazyLock::new(|| ureq::Agent::config_builder().http_status_as_error(false).build().into());
    let mut res = AGENT.get(&url).header("origin", "https://web.whatsapp.com").call()?;
    let status = res.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(MediaStatus(status).into());
    }
    let data = res.body_mut().with_config().limit(400 * 1024 * 1024).read_to_vec()?;
    decrypt(&data, &r.media_key, r.kind)
}

fn decrypt(data: &[u8], media_key_b64: &str, kind: MediaType) -> anyhow::Result<Vec<u8>> {
    let key = STANDARD.decode(media_key_b64)?;
    let mut expanded = [0u8; 112];
    Hkdf::<Sha256>::new(None, &key).expand(info_of(kind).as_bytes(), &mut expanded).map_err(|e| anyhow::anyhow!("{e}"))?;
    let (iv, cipher_key, mac_key) = (&expanded[..16], &expanded[16..48], &expanded[48..80]);
    if data.len() <= 10 {
        anyhow::bail!("Mídia corrompida.");
    }
    let (enc, mac) = data.split_at(data.len() - 10);
    let mut h = <Hmac<Sha256> as Mac>::new_from_slice(mac_key)?;
    h.update(iv);
    h.update(enc);
    if h.finalize().into_bytes()[..10] != *mac {
        anyhow::bail!("Mídia corrompida (assinatura não confere).");
    }
    let plain = cbc::Decryptor::<Aes256>::new(cipher_key.into(), iv.into())
        .decrypt_padded_vec_mut::<Pkcs7>(enc)
        .map_err(|e| anyhow::anyhow!("Mídia corrompida ({e})."))?;
    Ok(plain)
}

// ---- mime.ts

fn extname(name: &str) -> &str {
    let base = name.rsplit('/').next().unwrap_or(name);
    match base.rfind('.') {
        Some(i) if i > 0 => &base[i..],
        _ => "",
    }
}

/// O tipo que quem enviou declarou, reduzido a `tipo/subtipo` em minúsculas. Parâmetros e o que não for um nome
/// de tipo ficam de fora: o navegador lê `image/png, text/html` como HTML.
fn clean_type(declared: &str) -> Option<String> {
    let base = inbox_core::js::js_trim(declared.split(';').next().unwrap_or("")).to_lowercase();
    let name = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"!#$&^_.+-".contains(&b));
    base.split_once('/').is_some_and(|(kind, sub)| name(kind) && name(sub)).then_some(base)
}

/// O que o navegador pode abrir na origem do app: mídia, PDF e texto puro. O resto só sai como download, porque
/// HTML, SVG e XML abertos como página rodam script com acesso à API local.
pub fn opens_inline(served: &str) -> bool {
    let Some(base) = clean_type(served) else { return false };
    match base.split_once('/') {
        Some(("image" | "video" | "audio", sub)) => !sub.ends_with("+xml"),
        _ => matches!(base.as_str(), "application/pdf" | "text/plain" | "text/csv" | "application/json"),
    }
}

/// O tipo devolvido ao navegador: nunca o texto que veio de fora, só um nome de tipo válido ou um fixo daqui.
pub fn served_type(mimetype: &str, file_name: Option<&str>) -> String {
    if let Some(declared) = clean_type(mimetype).filter(|t| t != "application/octet-stream") {
        return declared;
    }
    let by_ext = match extname(file_name.unwrap_or("")).to_lowercase().as_str() {
        ".pdf" => Some("application/pdf"),
        ".png" => Some("image/png"),
        ".jpg" | ".jpeg" => Some("image/jpeg"),
        ".gif" => Some("image/gif"),
        ".webp" => Some("image/webp"),
        ".txt" => Some("text/plain; charset=utf-8"),
        ".csv" => Some("text/csv; charset=utf-8"),
        _ => None,
    };
    by_ext.unwrap_or("application/octet-stream").to_string()
}

/// Igual ao `KNOWN_EXT` de `server/mime.ts`.
pub const KNOWN_EXT: &[&str] = &[
    ".pdf", ".png", ".jpg", ".jpeg", ".gif", ".webp", ".txt", ".csv", ".mp4", ".3gp", ".ogg", ".opus", ".mp3", ".m4a", ".aac", ".doc", ".docx", ".xls", ".xlsx", ".ppt", ".pptx", ".zip", ".json", ".jfif", ".heic", ".mov", ".heif", ".jpe", ".m4v", ".oga", ".mpga", ".m4r", ".rtf", ".xlsm", ".xlsb",
];

/// Nome do arquivo baixado; sem extensão reconhecida ganha a do tipo, senão o Windows não sabe abrir.
pub fn download_name(mimetype: &str, file_name: Option<&str>) -> String {
    let trimmed = file_name.map(inbox_core::js::js_trim).filter(|n| !n.is_empty());
    let base = trimmed.unwrap_or("arquivo");
    // Ponto no nome ("Booking #38.155 receipt", "Booking.com") não é extensão: só vale a reconhecida.
    if KNOWN_EXT.contains(&extname(base).to_lowercase().as_str()) {
        return base.to_string();
    }
    let ext = match inbox_core::js::js_trim(mimetype.split(';').next().unwrap_or("")).to_lowercase().as_str() {
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "video/mp4" => ".mp4",
        "video/3gpp" => ".3gp",
        "audio/ogg" => ".ogg",
        "audio/mpeg" => ".mp3",
        "audio/mp4" => ".m4a",
        "audio/aac" => ".aac",
        "application/pdf" => ".pdf",
        "application/msword" => ".doc",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => ".docx",
        "application/vnd.ms-excel" => ".xls",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => ".xlsx",
        "application/vnd.ms-powerpoint" => ".ppt",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => ".pptx",
        _ => "",
    };
    format!("{base}{ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nomes_e_tipos() {
        assert_eq!(ext_of("audio/ogg; codecs=opus"), "ogg");
        assert_eq!(album_kind("image/gif"), None);
        assert_eq!(album_kind("Video/MP4"), Some("video"));
        assert_eq!(served_type("application/octet-stream", Some("a.PDF")), "application/pdf");
        let served = |declared: &str| served_type(declared, None);
        assert_eq!(served(" Audio/OGG ; codecs=opus"), "audio/ogg");
        assert_eq!(served("image/png;,text/html"), "image/png");
        assert_eq!(served("image/png\n"), "image/png");
        for garbage in ["image/png, text/html", "image/png,text/html", "image/svg+xml x", "image/é", "image/", "/png", "html", ""] {
            assert_eq!(served(garbage), "application/octet-stream", "{garbage}");
        }
        assert_eq!(served_type("image/png, text/html", Some("a.pdf")), "application/pdf");
        for inline in ["application/pdf", "image/png", "IMAGE/JPEG", "video/mp4", "audio/ogg; codecs=opus", "text/plain; charset=utf-8", "text/csv", "application/json", "application/pdf;,text/html"] {
            assert!(opens_inline(&served(inline)), "{inline}");
        }
        for download in ["text/html", " Text/HTML ; charset=utf-8", "image/svg+xml", "image/x+xml", "video/x+xml", "application/xhtml+xml", "text/xml", "application/xml", "application/octet-stream", "application/msword", "text/javascript", "image/png, text/html", "image/svg+xml x"] {
            assert!(!opens_inline(&served(download)), "{download}");
        }
        assert!(!opens_inline("image/png, text/html"));
        assert_eq!(download_name("image/png", Some("  ")), "arquivo.png");
        assert_eq!(download_name("image/png", Some("x.bin")), "x.bin.png");
        assert_eq!(download_name("application/pdf", Some("Booking #38.155 receipt")), "Booking #38.155 receipt.pdf");
        assert_eq!(download_name("application/pdf", Some("Recibo Booking.com")), "Recibo Booking.com.pdf");
        assert_eq!(download_name("application/pdf", Some("fatura.PDF")), "fatura.PDF");
        assert_eq!(download_name("audio/ogg; codecs=opus", Some("voz.opus")), "voz.opus");
        assert_eq!(download_name("application/octet-stream", Some("planta.dwg")), "planta.dwg");
        assert_eq!(download_name("application/msword", Some("Proposta 12.2026")), "Proposta 12.2026.doc");
        assert_eq!(download_name("audio/ogg", Some("voz.oga")), "voz.oga");
        assert_eq!(media_file(Path::new("/m"), "a", "b", "image/jpeg").extension().unwrap(), "jpg");
    }
}
