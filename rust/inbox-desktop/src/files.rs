//! Mídia de uma mensagem como arquivo de verdade no disco (porte de `desktop/files.ts`), para copiar
//! ou abrir no app padrão sem passar pela pasta Downloads.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

/// Nome válido no Windows: sem caracteres reservados, nomes de dispositivo nem ponto/espaço no fim.
pub fn safe_file_name(name: &str) -> String {
    let replaced: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || (c as u32) < 32 { '_' } else { c }).collect();
    let clean = replaced.trim_end_matches(['.', ' ']).trim();
    // O corte do nome longo preserva a extensão: sem ela o arquivo não abre.
    let clean: String = match extension(clean) {
        Some(ext) if clean.chars().count() > 150 => clean.chars().take(149 - ext.len()).chain(['.']).chain(ext.chars()).collect(),
        _ => clean.chars().take(150).collect(),
    };
    let stem = clean.split('.').next().unwrap_or("").to_lowercase();
    let reserved = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || ((stem.starts_with("com") || stem.starts_with("lpt")) && stem.len() == 4 && stem.as_bytes()[3].is_ascii_digit());
    if clean.is_empty() || reserved { format!("arquivo{}", if clean.is_empty() { String::new() } else { format!("_{clean}") }) } else { clean }
}

/// Extensão para o filtro do "Salvar como" (sem o ponto). `None` quando o que vem depois do último
/// ponto não parece extensão (só números, como em "Fatura 12.2026", é parte do nome).
pub fn extension(name: &str) -> Option<&str> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && (1..=10).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) && ext.chars().any(|c| c.is_ascii_alphabetic())).then_some(ext)
}

/// Garante a extensão do original no caminho escolhido: com as extensões ocultas no Windows (ou no
/// Linux, onde o diálogo não completa o nome) o caminho volta sem ela e o arquivo não abre.
/// Extensão conhecida que a pessoa digitou fica como está, no caminho que ela confirmou.
/// O nome completado não foi confirmado no diálogo: se já existir, ganha um número em vez de sobrescrever.
pub fn with_extension(path: PathBuf, ext: Option<&str>) -> PathBuf {
    let Some(ext) = ext else { return path };
    let keep = |e: &str| e.eq_ignore_ascii_case(ext) || inbox_server::KNOWN_EXT.contains(&format!(".{}", e.to_lowercase()).as_str());
    if path.extension().and_then(|e| e.to_str()).is_some_and(keep) {
        return path;
    }
    let stem = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut full = path.with_file_name(format!("{stem}.{ext}"));
    let mut n = 2;
    while full.exists() {
        full = path.with_file_name(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    full
}

/// Nome vindo do content-disposition do servidor local (filename*=UTF-8''...).
pub fn file_name_from_disposition(header: Option<&str>) -> Option<String> {
    let h = header?;
    let lower = h.to_lowercase();
    if let Some(i) = lower.find("filename*=utf-8''") {
        let raw = h[i + "filename*=utf-8''".len()..].split(';').next()?;
        return percent_decode(raw);
    }
    let i = lower.find("filename=\"")? + "filename=\"".len();
    let end = h[i..].find('"')?;
    Some(h[i..i + end].to_string())
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

static PART: AtomicU64 = AtomicU64::new(0);

/// Baixa a mídia do servidor local para uma pasta temporária e devolve o caminho. Cada mensagem tem a
/// própria subpasta: nomes iguais em conversas diferentes não se sobrescrevem. Bloqueante.
pub fn media_to_temp(origin: &str, chat_jid: &str, id: &str, temp_dir: &Path) -> Result<PathBuf> {
    let url = format!("{origin}/api/media/{}/{}?download=1", encode(chat_jid), encode(id));
    let mut res = crate::platform::http(Duration::from_secs(120)).get(&url).call()?;
    if res.status().as_u16() >= 400 {
        let status = res.status().as_u16();
        let body = res.body_mut().read_to_string().unwrap_or_default();
        let msg = serde_json::from_str::<serde_json::Value>(&body).ok().and_then(|v| v["error"].as_str().map(String::from));
        bail!("{}", msg.unwrap_or_else(|| format!("Não foi possível baixar a mídia (HTTP {status}).")));
    }
    let digest = Sha256::digest(format!("{chat_jid}|{id}"));
    let dir = temp_dir.join(digest.iter().take(8).map(|b| format!("{b:02x}")).collect::<String>());
    let name = file_name_from_disposition(res.headers().get("content-disposition").and_then(|v| v.to_str().ok())).unwrap_or_else(|| "arquivo".into());
    let path = dir.join(safe_file_name(&name));
    if path.exists() {
        return Ok(path);
    }
    std::fs::create_dir_all(&dir)?;
    // Grava ao lado e renomeia: uma queda no meio não deixa um arquivo pela metade com o nome final.
    let part = dir.join(format!("{}.{}.part", std::process::id(), PART.fetch_add(1, Ordering::Relaxed)));
    let mut file = std::fs::File::create(&part)?;
    std::io::copy(&mut res.body_mut().as_reader(), &mut file).context("baixar a mídia")?;
    drop(file);
    std::fs::rename(&part, &path)?;
    Ok(path)
}

/// Nomes sem repetição para colar vários arquivos na mesma pasta: "foto.jpg", "foto (2).jpg"…
pub fn bundle_names(names: &[String]) -> Vec<String> {
    let mut used = HashSet::new();
    names
        .iter()
        .map(|name| {
            let (stem, ext) = match name.rfind('.').filter(|i| *i > 0) {
                Some(i) => (&name[..i], &name[i..]),
                None => (name.as_str(), ""),
            };
            let mut candidate = name.clone();
            let mut n = 2;
            while used.contains(&candidate.to_lowercase()) {
                candidate = format!("{stem} ({n}){ext}");
                n += 1;
            }
            used.insert(candidate.to_lowercase());
            candidate
        })
        .collect()
}

/// Caminhos prontos para copiar juntos: quem repete o nome de outro ganha uma cópia renomeada na própria pasta.
pub fn bundle_paths(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut unique: Vec<PathBuf> = Vec::new();
    for p in paths {
        if !unique.contains(p) {
            unique.push(p.clone());
        }
    }
    let base = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let names = bundle_names(&unique.iter().map(base).collect::<Vec<_>>());
    unique
        .iter()
        .zip(names)
        .map(|(path, name)| {
            if name == base(path) {
                return Ok(path.clone());
            }
            let renamed = path.with_file_name(name);
            if !renamed.exists() {
                std::fs::copy(path, &renamed)?;
            }
            Ok(renamed)
        })
        .collect()
}

/// Lê o arquivo inteiro (usado pela cópia de imagem).
pub fn read_all(path: &Path) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    std::fs::File::open(path)?.read_to_end(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(safe_file_name("a<b>:c.txt. "), "a_b__c.txt");
        assert_eq!(safe_file_name("CON.txt"), "arquivo_CON.txt");
        assert_eq!(safe_file_name("   "), "arquivo");
        assert_eq!(safe_file_name(&format!("{}.pdf", "ç".repeat(200))), format!("{}.pdf", "ç".repeat(146)));
        assert_eq!(bundle_names(&["foto.jpg".into(), "FOTO.jpg".into(), "x".into(), "x".into()]), ["foto.jpg", "FOTO (2).jpg", "x", "x (2)"]);
    }

    #[test]
    fn save_keeps_extension() {
        assert_eq!(extension("Recibo.pdf"), Some("pdf"));
        assert_eq!(extension("Booking #38.155 receipt"), None);
        assert_eq!(extension("Fatura 12.2026"), None);
        assert_eq!(extension("sem"), None);
        let dir = tempfile_dir();
        let p = |n: &str| dir.join(n);
        assert_eq!(with_extension(p("Recibo"), Some("pdf")), p("Recibo.pdf"));
        assert_eq!(with_extension(p("Booking #38.155"), Some("pdf")), p("Booking #38.155.pdf"));
        assert_eq!(with_extension(p("Recibo.PDF"), Some("pdf")), p("Recibo.PDF"));
        assert_eq!(with_extension(p("foto.jpeg"), Some("jpg")), p("foto.jpeg"));
        assert_eq!(with_extension(p("Recibo.pdf"), Some("com")), p("Recibo.pdf"));
        assert_eq!(with_extension(p("x"), None), p("x"));
        std::fs::write(p("Recibo.pdf"), "antigo").unwrap();
        assert_eq!(with_extension(p("Recibo"), Some("pdf")), p("Recibo (2).pdf"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn tempfile_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("inbox-salvar-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn disposition() {
        assert_eq!(file_name_from_disposition(Some("attachment; filename*=UTF-8''a%20%C3%A7.pdf")).as_deref(), Some("a ç.pdf"));
        assert_eq!(file_name_from_disposition(Some("attachment; filename=\"b.txt\"")).as_deref(), Some("b.txt"));
        assert_eq!(file_name_from_disposition(None), None);
    }
}
