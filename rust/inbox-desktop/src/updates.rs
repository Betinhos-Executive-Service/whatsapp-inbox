//! Atualização pelo GitHub Releases (Betinhos-Executive-Service/whatsapp-inbox), porte de `desktop/updates.ts`.
//! Consulta a cada 2 minutos; só baixa quando a pessoa pede ("Atualizar agora").
//!
//! Sem chaves de assinatura do Tauri: a integridade vem do `sha512` do `latest.yml` que o
//! electron-builder já publica (a release continua com o mesmo `latest.yml` e o mesmo instalador).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;
use serde_json::{Value, json};
use sha2::{Digest, Sha512};

pub const OWNER: &str = "Betinhos-Executive-Service";
pub const REPO: &str = "whatsapp-inbox";
const CHECK_EVERY: Duration = Duration::from_secs(120);

/// Arquivo de feed do sistema (as releases antigas não têm o do Linux).
pub const FEED: &str = if cfg!(windows) { "latest.yml" } else { "latest-linux.yml" };

#[derive(Clone, Debug)]
struct Release {
    version: String,
    file: String,
    sha512: Option<String>,
}

/// Lê `version`, primeiro `url` e `sha512` do latest.yml do electron-builder (YAML simples, sem lib).
fn parse_feed(text: &str) -> Option<Release> {
    let (mut version, mut file, mut sha) = (None, None, None);
    for line in text.lines() {
        let t = line.trim().trim_start_matches("- ");
        let val = |k: &str| t.strip_prefix(k).map(|v| v.trim().trim_matches(['\'', '"']).to_string());
        if !line.starts_with(' ') && version.is_none() {
            version = val("version:");
        }
        if file.is_none() {
            file = val("url:");
        } else if sha.is_none() && file.is_some() {
            sha = val("sha512:");
        }
    }
    Some(Release { version: version?, file: file?, sha512: sha })
}

fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut it = v.trim_start_matches('v').split('.');
    let out = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    it.next().is_none().then_some(out)
}

type Publish = Box<dyn Fn(&Value) + Send + Sync>;
/// Instalador baixado e conferido: o app encerra as contas e entrega a vez (ver `shell.rs`).
type Install = Box<dyn Fn(PathBuf, String) + Send + Sync>;

pub struct Updates {
    current: String,
    packaged: bool,
    log_file: PathBuf,
    state: Mutex<Value>,
    latest: Mutex<Option<Release>>,
    publish: Publish,
    install: Install,
}

impl Updates {
    pub fn new(current: String, packaged: bool, log_dir: &Path, publish: Publish, install: Install) -> Arc<Self> {
        Arc::new(Self {
            current,
            packaged,
            log_file: log_dir.join("atualizacao.log"),
            state: Mutex::new(json!({"status": "idle"})),
            latest: Mutex::new(None),
            publish,
            install,
        })
    }

    /// Log em logs/atualizacao.log: mostra onde uma atualização parou. Nunca derruba a atualização.
    pub fn log(&self, level: &str, msg: &str) {
        let _ = std::fs::create_dir_all(self.log_file.parent().unwrap_or(Path::new(".")));
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.log_file) {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let _ = writeln!(f, "{secs} [{level}] {msg}");
        }
    }

    pub fn get(&self) -> Value {
        self.state.lock().unwrap().clone()
    }

    fn status(&self) -> String {
        self.state.lock().unwrap()["status"].as_str().unwrap_or("").to_string()
    }

    fn set(&self, next: Value) {
        *self.state.lock().unwrap() = next.clone();
        (self.publish)(&next);
    }

    fn busy(&self) -> bool {
        matches!(self.status().as_str(), "downloading" | "installing")
    }

    fn fetch_feed(&self, url: &str) -> Result<Release> {
        let mut res = crate::platform::http(Duration::from_secs(30)).get(url).call()?;
        if res.status().as_u16() != 200 {
            bail!("GitHub respondeu {}.", res.status().as_u16());
        }
        parse_feed(&res.body_mut().read_to_string()?).context("latest.yml inválido")
    }

    /// Consulta a release mais nova. `explicit`: pedido da tela (mostra "verificando" e o erro).
    pub fn check(self: &Arc<Self>, explicit: bool) -> Value {
        if !self.packaged {
            return if explicit { json!({"status": "error", "version": null, "message": "Atualização só funciona no app instalado."}) } else { self.get() };
        }
        if self.busy() {
            return self.get();
        }
        if explicit {
            self.set(json!({"status": "checking"}));
        }
        match self.fetch_feed(&format!("https://github.com/{OWNER}/{REPO}/releases/latest/download/{FEED}")) {
            Ok(rel) => {
                let newer = parse_version(&rel.version) > parse_version(&self.current) && parse_version(&rel.version).is_some();
                if newer {
                    if !self.busy() {
                        self.set(json!({"status": "available", "version": rel.version}));
                    }
                    *self.latest.lock().unwrap() = Some(rel);
                } else if matches!(self.status().as_str(), "checking" | "idle") {
                    self.set(json!({"status": "latest", "checkedAt": crate::now_ms()}));
                }
            }
            // Falha de consulta sem aviso aberto não incomoda ninguém.
            Err(e) if explicit => self.set(json!({"status": "error", "version": null, "message": e.to_string()})),
            Err(e) => self.log("warn", &format!("consulta falhou: {e}")),
        }
        self.get()
    }

    /// "Atualizar agora": baixa a versão que a consulta achou, em segundo plano.
    pub fn install_latest(self: &Arc<Self>) -> Value {
        let Some(rel) = self.latest.lock().unwrap().clone() else { return self.get() };
        if self.busy() {
            return self.get();
        }
        self.set(json!({"status": "downloading", "version": rel.version, "percent": 0}));
        let me = self.clone();
        std::thread::spawn(move || me.download_and_install(rel));
        self.get()
    }

    /// Escolher a versão: cada release tem o seu latest.yml; ler o dela instala exatamente essa (mais nova ou mais antiga).
    pub fn install_version(self: &Arc<Self>, version: &str) -> Value {
        if parse_version(version).is_none() {
            return self.get();
        }
        if !self.packaged {
            return json!({"status": "error", "version": version, "message": "Instalar versões só funciona no app instalado."});
        }
        if self.busy() || version == self.current {
            return self.get();
        }
        self.set(json!({"status": "downloading", "version": version, "percent": 0}));
        let (me, version) = (self.clone(), version.to_string());
        std::thread::spawn(move || {
            match me.fetch_feed(&format!("https://github.com/{OWNER}/{REPO}/releases/download/v{version}/{FEED}")) {
                Ok(rel) if rel.version == version => me.download_and_install(rel),
                Ok(_) => me.set(json!({"status": "error", "version": version, "message": format!("A release v{version} não tem instalador válido.")})),
                Err(e) => me.set(json!({"status": "error", "version": version, "message": e.to_string()})),
            }
        });
        self.get()
    }

    fn download_and_install(self: &Arc<Self>, rel: Release) {
        match self.download(&rel) {
            Ok(path) => {
                self.set(json!({"status": "installing", "version": rel.version}));
                self.log("info", &format!("Baixada v{}; encerrando o app para instalar.", rel.version));
                (self.install)(path, rel.version);
            }
            Err(e) => {
                self.log("error", &format!("download falhou: {e:#}"));
                self.set(json!({"status": "error", "version": rel.version, "message": e.to_string()}));
            }
        }
    }

    fn download(&self, rel: &Release) -> Result<PathBuf> {
        let url = format!("https://github.com/{OWNER}/{REPO}/releases/download/v{}/{}", rel.version, rel.file);
        let dir = std::env::temp_dir().join("WhatsApp Inbox").join("update");
        std::fs::create_dir_all(&dir)?;
        // Nome do arquivo vem do feed: só o último componente, para nunca sair da pasta temporária.
        let target = dir.join(Path::new(&rel.file).file_name().context("nome do instalador")?);
        let mut res = crate::platform::http(Duration::from_secs(1800)).get(&url).call()?;
        if res.status().as_u16() != 200 {
            bail!("GitHub respondeu {} ao baixar o instalador.", res.status().as_u16());
        }
        let total = res.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        let mut reader = res.body_mut().as_reader();
        let part = target.with_extension("part");
        let mut file = std::fs::File::create(&part)?;
        let (mut hash, mut done, mut last, mut buf) = (Sha512::new(), 0u64, -1i64, vec![0u8; 64 * 1024]);
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
            done += n as u64;
            let percent = if total > 0 { (done * 100 / total) as i64 } else { 0 };
            if percent != last {
                last = percent;
                self.set(json!({"status": "downloading", "version": rel.version, "percent": percent}));
            }
        }
        drop(file);
        let got = base64::engine::general_purpose::STANDARD.encode(hash.finalize());
        // Sem assinatura do Tauri, o sha512 do feed é a única checagem: feed sem ele não instala.
        if rel.sha512.as_deref() != Some(got.as_str()) {
            let _ = std::fs::remove_file(&part);
            bail!("O instalador baixado não confere com o sha512 da release (ou a release não informa o sha512).");
        }
        std::fs::rename(&part, &target)?;
        Ok(target)
    }

    /// Releases publicadas com instalador para este sistema, para "escolher a versão".
    pub fn list(&self) -> Result<Value> {
        let mut res = crate::platform::http(Duration::from_secs(30))
            .get(&format!("https://api.github.com/repos/{OWNER}/{REPO}/releases?per_page=30"))
            .header("accept", "application/vnd.github+json")
            .call()?;
        if res.status().as_u16() != 200 {
            bail!("GitHub respondeu {}.", res.status().as_u16());
        }
        let releases: Vec<Value> = res.body_mut().read_json()?;
        let out: Vec<Value> = releases
            .iter()
            .filter(|r| r["draft"] != true && r["prerelease"] != true)
            .filter_map(|r| {
                let version = r["tag_name"].as_str()?.trim_start_matches('v').to_string();
                parse_version(&version)?;
                r["assets"].as_array()?.iter().any(|a| a["name"] == FEED).then(|| {
                    json!({"version": version, "date": r["published_at"], "notes": r["body"].as_str().unwrap_or(""), "current": version == self.current})
                })
            })
            .collect();
        Ok(Value::Array(out))
    }

    /// Consulta de 2 em 2 minutos, em thread própria.
    pub fn spawn_loop(self: &Arc<Self>) {
        let me = self.clone();
        std::thread::spawn(move || loop {
            me.check(false);
            std::thread::sleep(CHECK_EVERY);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feed_and_versions() {
        let yml = "version: 0.0.167\nfiles:\n  - url: WhatsApp-Inbox-Setup-0.0.167.exe\n    sha512: abc==\n    size: 10\npath: WhatsApp-Inbox-Setup-0.0.167.exe\nsha512: abc==\nreleaseDate: '2026'\n";
        let r = parse_feed(yml).unwrap();
        assert_eq!((r.version.as_str(), r.file.as_str(), r.sha512.as_deref()), ("0.0.167", "WhatsApp-Inbox-Setup-0.0.167.exe", Some("abc==")));
        assert!(parse_version("0.0.167") > parse_version("0.0.166"));
        assert!(parse_version("0.1.0") > parse_version("0.0.999"));
        assert_eq!(parse_version("1.2"), None);
    }
}
