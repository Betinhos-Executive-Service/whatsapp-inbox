//! Log de envios (`envios.log`) e de conexão (`conexao.log`): texto simples, uma linha por evento,
//! rotacionado acima de 1 MB (porte de `server/delivery-log.ts`).

use std::io::Write;
use std::path::{Path, PathBuf};

use inbox_core::wa::DeliveryEntry;

use crate::zip::civil_br;

const ROTATE_BYTES: u64 = 1_000_000;

/// "AAAA-MM-DD HH:mm:ss" no horário de Brasília.
pub fn stamp(ms: i64) -> String {
    let (y, mo, d, h, mi, s) = civil_br(ms);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

/// `(ms / 1000).toFixed(1)` com vírgula: o JavaScript arredonda o empate exato para cima.
fn seconds(ms: u64) -> String {
    let tenths = (ms + 50) / 100;
    format!("{},{}", tenths / 10, tenths % 10)
}

pub fn format_entry(e: &DeliveryEntry, at_ms: i64) -> String {
    let who = e.jid.split('@').next().unwrap_or("");
    let mut cols = vec![
        stamp(at_ms),
        if e.ok { "OK  ".to_string() } else { "ERRO".to_string() },
        format!("{:<8}", e.kind),
        who.to_string(),
        format!("id={}", e.id.as_deref().unwrap_or("-")),
        format!("{}s", seconds(e.ms)),
    ];
    if !e.ok {
        let err = e.error.as_deref().map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty());
        cols.push(err.unwrap_or_else(|| "erro desconhecido".into()));
    }
    cols.join("  ")
}

/// Para onde vai o log que passou de 1 MB.
pub fn rotated(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".1");
    name.into()
}

/// Acrescenta uma linha; acima de 1 MB o arquivo vira `.1`. Falha de disco não derruba o app.
pub fn append_rotated(file: &Path, line: &str) {
    let run = || -> std::io::Result<()> {
        if file.metadata().is_ok_and(|m| m.len() > ROTATE_BYTES) {
            std::fs::rename(file, rotated(file))?;
        }
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(file)?;
        f.write_all(format!("{line}\n").as_bytes())
    };
    if let Err(e) = run() {
        eprintln!("Não deu para gravar {}: {e}", file.display());
    }
}

pub struct DeliveryLog {
    pub file: PathBuf,
}

impl DeliveryLog {
    pub fn new(file: PathBuf) -> Self {
        Self { file }
    }

    pub fn record(&self, entry: &DeliveryEntry, at_ms: i64) {
        let line = format_entry(entry, at_ms);
        append_rotated(&self.file, &line);
        if !entry.ok {
            eprintln!("Envio falhou: {line}");
        }
    }

    /// Últimas `limit` linhas, da mais recente para a mais antiga.
    pub fn tail(&self, limit: usize) -> Vec<String> {
        let Ok(text) = std::fs::read_to_string(&self.file) else { return Vec::new() };
        let lines: Vec<&str> = text.split('\n').filter(|l| !l.is_empty()).collect();
        lines[lines.len().saturating_sub(limit)..].iter().rev().map(|s| s.to_string()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formato_do_log() {
        let e = DeliveryEntry { kind: "texto".into(), jid: "5511999@s.whatsapp.net".into(), id: Some("ABC".into()), ok: false, ms: 1250, error: Some("falha  de\nrede".into()) };
        // 2026-01-01 03:00:00Z = 00:00:00 em Brasília
        assert_eq!(format_entry(&e, 1_767_236_400_000), "2026-01-01 00:00:00  ERRO  texto     5511999  id=ABC  1,3s  falha de rede");
    }
}
