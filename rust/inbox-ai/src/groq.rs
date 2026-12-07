//! Transcrição de áudio pela Groq (Whisper Large v3 Turbo) e cache em disco (porte de `server/groq.ts`).

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use reqwest::Client;
use reqwest::multipart::{Form, Part};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::js::trim;

pub const GROQ_ENDPOINT: &str = "https://api.groq.com/openai/v1/audio/transcriptions";
pub const GROQ_TRANSCRIBE_MODEL: &str = "whisper-large-v3-turbo";
/// Limite de upload da Groq no plano gratuito/dev.
const MAX_BYTES: usize = 25 * 1024 * 1024;

/// Tipo base do mimetype e a extensão do arquivo enviado.
pub fn audio_kind(mimetype: &str) -> (String, &'static str) {
    let base = trim(mimetype.split(';').next().unwrap_or("")).to_string();
    let base = if base.is_empty() { "audio/ogg".to_string() } else { base };
    let ext = match base.as_str() {
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        "audio/webm" => "webm",
        _ => "ogg",
    };
    (base, ext)
}

/// Substitui `transcribeAudio`. `endpoint` só muda nos testes.
pub async fn transcribe_audio(client: &Client, endpoint: &str, key: &str, body: Vec<u8>, mimetype: &str) -> Result<String> {
    if body.len() > MAX_BYTES {
        bail!("Áudio grande demais para transcrever (limite de 25 MB).");
    }
    let (base, ext) = audio_kind(mimetype);
    let file = Part::bytes(body).file_name(format!("audio.{ext}")).mime_str(&base).map_err(|e| anyhow!(e.to_string()))?;
    let form = Form::new().part("file", file).text("model", GROQ_TRANSCRIBE_MODEL).text("language", "pt").text("response_format", "json").text("temperature", "0");
    // O fetch do Node não repete nem traduz o erro de rede: a mensagem original sobe.
    let res = client.post(endpoint).header("authorization", format!("Bearer {key}")).multipart(form).send().await.map_err(|_| anyhow!("fetch failed"))?;
    let status = res.status();
    let data: Option<Value> = res.text().await.ok().and_then(|t| serde_json::from_str(&t).ok());
    if !status.is_success() {
        match status.as_u16() {
            401 => bail!("Chave da Groq inválida. Confira em Configurações › IA."),
            429 => bail!("Limite da Groq atingido. Tente de novo em instantes."),
            s => {
                let detail = data.as_ref().and_then(|d| d.pointer("/error/message")).and_then(Value::as_str).filter(|m| !m.is_empty());
                match detail {
                    Some(m) => bail!("A Groq não transcreveu o áudio ({s}: {m})."),
                    None => bail!("A Groq não transcreveu o áudio ({s})."),
                }
            }
        }
    }
    Ok(trim(data.as_ref().and_then(|d| d.get("text")).and_then(Value::as_str).unwrap_or("")).to_string())
}

fn cache_file(dir: &Path, chat_jid: &str, id: &str, ext: &str) -> PathBuf {
    let digest = Sha256::digest(format!("{chat_jid}|{id}").as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    dir.join(format!("{}.{ext}", &hex[..32]))
}

pub async fn cached_transcript(dir: &Path, chat_jid: &str, id: &str) -> Option<String> {
    tokio::fs::read_to_string(cache_file(dir, chat_jid, id, "txt")).await.ok()
}

async fn write_atomic(file: PathBuf, dir: &Path, content: &str) -> Result<()> {
    tokio::fs::create_dir_all(dir).await?;
    let mut part = file.clone().into_os_string();
    part.push(".part");
    tokio::fs::write(&part, content).await?;
    tokio::fs::rename(&part, &file).await?;
    Ok(())
}

pub async fn save_transcript(dir: &Path, chat_jid: &str, id: &str, text: &str) -> Result<()> {
    write_atomic(cache_file(dir, chat_jid, id, "txt"), dir, text).await
}

/// Resumo do áudio (JSON), guardado junto da transcrição.
pub async fn cached_audio_summary(dir: &Path, chat_jid: &str, id: &str) -> Option<Value> {
    let raw = tokio::fs::read_to_string(cache_file(dir, chat_jid, id, "summary.json")).await.ok()?;
    if raw.is_empty() { None } else { serde_json::from_str(&raw).ok() }
}

pub async fn save_audio_summary(dir: &Path, chat_jid: &str, id: &str, summary: &Value) -> Result<()> {
    write_atomic(cache_file(dir, chat_jid, id, "summary.json"), dir, &summary.to_string()).await
}
