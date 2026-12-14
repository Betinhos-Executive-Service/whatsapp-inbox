//! Registro das contas de WhatsApp (porte de `desktop/accounts.ts`): cada conta é uma instância
//! separada (servidor, banco, auth e configurações próprios) dentro da mesma janela.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::now_ms;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Account {
    pub id: String,
    pub name: String,
    // Mesmos nomes do accounts.json do Electron: quem atualiza não perde as contas.
    #[serde(rename = "dataDir")]
    pub data_dir: String,
    #[serde(rename = "createdAt", default)]
    pub created_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Registry {
    pub accounts: Vec<Account>,
    pub active: String,
}

pub const MAX_ACCOUNTS: usize = 9;
const MAX_NAME: usize = 40;
const FILE: &str = "accounts.json";

/// Nome limpo e curto; vazio vira o padrão.
pub fn clean_name(name: &str, fallback: &str) -> String {
    let joined = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean: String = joined.chars().take(MAX_NAME).collect();
    let clean = clean.trim().to_string();
    if clean.is_empty() { fallback.to_string() } else { clean }
}

/// Lê o registro. Sem arquivo (instalação de antes das várias contas), a conta principal
/// aponta para a pasta `data` de sempre: nada é movido e as conversas continuam lá.
pub fn load(user_data: &Path) -> Result<Registry> {
    if let Ok(text) = std::fs::read_to_string(user_data.join(FILE)) {
        // Arquivo corrompido: recomeça pela conta principal, que nunca perde os dados.
        if let Ok(mut raw) = serde_json::from_str::<Registry>(&text) {
            raw.accounts.retain(|a| !a.id.is_empty());
            if !raw.accounts.is_empty() {
                if !raw.accounts.iter().any(|a| a.id == raw.active) {
                    raw.active = raw.accounts[0].id.clone();
                }
                return Ok(raw);
            }
        }
    }
    let registry = Registry {
        accounts: vec![Account { id: "principal".into(), name: "Principal".into(), data_dir: user_data.join("data").to_string_lossy().into(), created_at: now_ms() }],
        active: "principal".into(),
    };
    save(user_data, &registry)?;
    Ok(registry)
}

/// Escrita atômica: um app fechado no meio nunca deixa o registro pela metade.
pub fn save(user_data: &Path, registry: &Registry) -> Result<()> {
    std::fs::create_dir_all(user_data)?;
    let file = user_data.join(FILE);
    let tmp = user_data.join(format!("{FILE}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string_pretty(registry)?)?;
    std::fs::rename(tmp, file)?;
    Ok(())
}

pub fn add(user_data: &Path, registry: &Registry, name: &str) -> Result<(Registry, Account)> {
    use rand::Rng;
    if registry.accounts.len() >= MAX_ACCOUNTS {
        bail!("Limite de {MAX_ACCOUNTS} contas.");
    }
    let id = loop {
        let bytes: [u8; 4] = rand::rng().random();
        let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        if !registry.accounts.iter().any(|a| a.id == id) {
            break id;
        }
    };
    let account = Account {
        name: clean_name(name, &format!("Conta {}", registry.accounts.len() + 1)),
        data_dir: user_data.join("accounts").join(&id).to_string_lossy().into(),
        created_at: now_ms(),
        id: id.clone(),
    };
    let mut accounts = registry.accounts.clone();
    accounts.push(account.clone());
    Ok((Registry { accounts, active: id }, account))
}

pub fn rename(registry: &Registry, id: &str, name: &str) -> Registry {
    let mut next = registry.clone();
    for a in next.accounts.iter_mut().filter(|a| a.id == id) {
        a.name = clean_name(name, &a.name.clone());
    }
    next
}

/// A última conta não sai: o app sempre tem pelo menos uma.
pub fn remove(registry: &Registry, id: &str) -> Result<Registry> {
    if registry.accounts.len() <= 1 {
        bail!("O app precisa de pelo menos uma conta.");
    }
    let accounts: Vec<Account> = registry.accounts.iter().filter(|a| a.id != id).cloned().collect();
    let active = if registry.active == id { accounts[0].id.clone() } else { registry.active.clone() };
    Ok(Registry { accounts, active })
}

pub fn set_active(registry: &Registry, id: &str) -> Registry {
    if registry.accounts.iter().any(|a| a.id == id) { Registry { active: id.into(), ..registry.clone() } } else { registry.clone() }
}

/// A pasta só é apagada se for de uma conta adicionada (dentro de `accounts/`), nunca a `data` original.
pub fn is_removable_dir(user_data: &Path, account: &Account) -> bool {
    PathBuf::from(&account.data_dir) == user_data.join("accounts").join(&account.id)
}

const PORT_FILE: &str = "ui-port";

/// Porta em que a página da conta abriu da última vez (0: nunca houve ou valor inválido). A origem do
/// localStorage inclui a porta; reusá-la mantém rascunhos, tema e larguras entre aberturas.
pub fn saved_port(data_dir: &Path) -> u16 {
    std::fs::read_to_string(data_dir.join(PORT_FILE)).ok().and_then(|t| t.trim().parse::<u16>().ok()).filter(|p| *p >= 1024).unwrap_or(0)
}

/// Guarda a porta em uso; só escreve se mudou. Falhar é inofensivo: a próxima abertura sorteia outra.
pub fn save_port(data_dir: &Path, port: u16) {
    if saved_port(data_dir) == port {
        return;
    }
    let _ = std::fs::create_dir_all(data_dir);
    let _ = std::fs::write(data_dir.join(PORT_FILE), port.to_string());
}

/// Porta livre em 127.0.0.1 fora de `avoid` (portas guardadas de outras contas); 0 deixa o sistema sortear.
pub fn free_port(avoid: &[u16]) -> u16 {
    (0..20)
        .filter_map(|_| std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?.local_addr().ok())
        .map(|a| a.port())
        .find(|p| !avoid.contains(p))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_roundtrip_and_invalid_values() {
        let d = tmp("port");
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(saved_port(&d), 0);
        save_port(&d, 41234);
        assert_eq!(saved_port(&d), 41234);
        std::fs::write(d.join(PORT_FILE), " 41235\n").unwrap();
        assert_eq!(saved_port(&d), 41235);
        for bad in ["", "abc", "80", "70000", "-1"] {
            std::fs::write(d.join(PORT_FILE), bad).unwrap();
            assert_eq!(saved_port(&d), 0, "{bad:?}");
        }
        assert_eq!(saved_port(&d.join("inexistente")), 0);
    }

    #[test]
    fn free_port_skips_avoided() {
        let first = free_port(&[]);
        assert_ne!(first, 0);
        assert_ne!(free_port(&[first]), first);
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("inbox-accounts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn first_run_points_to_legacy_data_dir() {
        let d = tmp("first");
        let r = load(&d).unwrap();
        assert_eq!(r.accounts.len(), 1);
        assert_eq!(r.accounts[0].data_dir, d.join("data").to_string_lossy());
        assert_eq!(load(&d).unwrap(), r);
    }

    #[test]
    fn reads_electron_file_format() {
        let d = tmp("electron");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(FILE), r#"{"accounts":[{"id":"a","name":"A","dataDir":"/x","createdAt":1}],"active":"zzz"}"#).unwrap();
        assert_eq!(load(&d).unwrap().active, "a");
    }

    #[test]
    fn add_remove_rename_limits() {
        let d = tmp("ops");
        let mut r = load(&d).unwrap();
        for _ in 1..MAX_ACCOUNTS {
            r = add(&d, &r, "  Nova   conta ").unwrap().0;
        }
        assert!(add(&d, &r, "").is_err());
        let id = r.accounts[1].id.clone();
        assert_eq!(r.accounts[1].name, "Nova conta");
        assert!(is_removable_dir(&d, &r.accounts[1]));
        assert!(!is_removable_dir(&d, &r.accounts[0]));
        r = rename(&r, &id, "   ");
        assert_eq!(r.accounts[1].name, "Nova conta");
        let r2 = remove(&r, &r.active.clone()).unwrap();
        assert_eq!(r2.accounts.len(), MAX_ACCOUNTS - 1);
        assert!(remove(&load(&tmp("one")).unwrap(), "principal").is_err());
    }
}
