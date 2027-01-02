//! Trava da pasta de dados: um só app por vez escreve no banco e conecta ao WhatsApp.
//!
//! O app atual e o nativo abrem a mesma pasta. Dois conectados com a mesma sessão se derrubam
//! (`StreamReplaced`), então quem chega depois avisa e sai. A trava é do sistema operacional, presa
//! ao arquivo aberto: some sozinha quando o processo termina, mesmo morto à força, e por isso nunca
//! sobra trava velha para limpar.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;

/// Nome do arquivo de trava dentro da pasta de dados do app.
pub const ARQUIVO: &str = "inbox.lock";

/// Aviso de quem chegou depois, igual nos dois apps.
pub const JA_ABERTO: &str = "O Inbox já está aberto";

/// Segunda linha do aviso.
pub const JA_ABERTO_DETALHE: &str = "Feche a outra janela do Inbox antes de abrir esta. Duas abertas ao mesmo tempo derrubam a conexão com o WhatsApp.";

/// A pasta é deste processo enquanto este valor viver.
#[derive(Debug)]
pub struct TravaDePasta {
    _arquivo: File,
}

#[derive(Debug)]
pub enum FalhaDeTrava {
    /// Outro processo já tem a pasta.
    JaAberto,
    /// Não deu para criar ou abrir o arquivo de trava (pasta ausente, sem permissão).
    Arquivo(io::Error),
}

impl std::fmt::Display for FalhaDeTrava {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::JaAberto => f.write_str(JA_ABERTO),
            Self::Arquivo(e) => write!(f, "Não foi possível travar a pasta de dados: {e}"),
        }
    }
}

impl std::error::Error for FalhaDeTrava {}

impl TravaDePasta {
    /// Tenta ficar com a pasta, sem esperar. Não cria a pasta: quem chama decide se ela deve existir.
    pub fn tenta(pasta: &Path) -> Result<Self, FalhaDeTrava> {
        let arquivo = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(pasta.join(ARQUIVO)).map_err(FalhaDeTrava::Arquivo)?;
        match arquivo.try_lock() {
            Ok(()) => Ok(Self { _arquivo: arquivo }),
            Err(TryLockError::WouldBlock) => Err(FalhaDeTrava::JaAberto),
            Err(TryLockError::Error(e)) => Err(FalhaDeTrava::Arquivo(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pasta(nome: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("inbox-trava-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn quem_chega_depois_nao_entra() {
        let p = pasta("segundo");
        let primeira = TravaDePasta::tenta(&p).unwrap();
        assert!(matches!(TravaDePasta::tenta(&p), Err(FalhaDeTrava::JaAberto)));
        drop(primeira);
        // Solta ao cair: o próximo entra, e o arquivo que sobrou não segura ninguém.
        assert!(p.join(ARQUIVO).exists());
        assert!(TravaDePasta::tenta(&p).is_ok());
        let _ = std::fs::remove_dir_all(&p);
    }

    #[test]
    fn pastas_diferentes_nao_se_travam() {
        let (a, b) = (pasta("a"), pasta("b"));
        let _a = TravaDePasta::tenta(&a).unwrap();
        assert!(TravaDePasta::tenta(&b).is_ok());
    }

    #[test]
    fn pasta_ausente_nao_e_criada() {
        let p = std::env::temp_dir().join(format!("inbox-trava-ausente-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        assert!(matches!(TravaDePasta::tenta(&p), Err(FalhaDeTrava::Arquivo(_))));
        assert!(!p.exists());
    }
}
