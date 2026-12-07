//! Fotos de perfil em disco, porte de `server/photos.ts`: miniatura em cache (3 dias com foto,
//! 1 dia sem), nova tentativa só depois de 10 min de uma falha, no máximo 3 downloads ao mesmo tempo.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use inbox_core::Store;
use inbox_core::js::now_ms;
use inbox_core::wa::WaClient;
use tokio::sync::{Semaphore, broadcast};

const FRESH_MS: i64 = 3 * 86_400_000;
const NONE_MS: i64 = 86_400_000;
const RETRY_MS: i64 = 10 * 60_000;

type Shot = broadcast::Sender<Option<Arc<Vec<u8>>>>;

pub struct Photos {
    dir: PathBuf,
    store: Arc<Store>,
    wa: Arc<dyn WaClient>,
    failed: Mutex<HashMap<String, i64>>,
    inflight: Mutex<HashMap<String, Shot>>,
    gate: Semaphore,
}

fn file_name(jid: &str) -> String {
    let safe: String = jid.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    format!("{safe}.jpg")
}

impl Photos {
    pub fn new(dir: PathBuf, store: Arc<Store>, wa: Arc<dyn WaClient>) -> Self {
        Self { dir, store, wa, failed: Default::default(), inflight: Default::default(), gate: Semaphore::new(3) }
    }

    async fn read(&self, file: &str) -> Option<Vec<u8>> {
        tokio::fs::read(self.dir.join(file)).await.ok()
    }

    async fn url(&self, jid: &str, full: bool) -> Option<String> {
        if !self.wa.state().is_connected() {
            return None;
        }
        self.wa.photo_url(jid, full).await.ok().flatten()
    }

    /// Miniatura: do disco se recente; senão busca no WhatsApp (uma busca por contato de cada vez).
    pub async fn thumb(self: &Arc<Self>, jid: &str) -> Option<Arc<Vec<u8>>> {
        let store = self.store.clone();
        let key = jid.to_string();
        let cached = tokio::task::spawn_blocking(move || store.get_photo(&key)).await.ok()?.ok()?;
        if let Some(c) = &cached {
            let limit = if c.file.is_some() { FRESH_MS } else { NONE_MS };
            if now_ms() - c.fetched_at < limit {
                let bytes = match &c.file {
                    Some(f) => self.read(f).await,
                    None => None,
                };
                if bytes.is_some() || c.file.is_none() {
                    return bytes.map(Arc::new);
                }
            }
        }
        let stale = match cached.as_ref().and_then(|c| c.file.as_ref()) {
            Some(f) => self.read(f).await.map(Arc::new),
            None => None,
        };
        if self.failed.lock().unwrap().get(jid).is_some_and(|at| now_ms() - at < RETRY_MS) {
            return stale;
        }
        let (tx, mut rx) = {
            let mut map = self.inflight.lock().unwrap();
            if let Some(tx) = map.get(jid) {
                (None, tx.subscribe())
            } else {
                let (tx, rx) = broadcast::channel(1);
                map.insert(jid.to_string(), tx.clone());
                (Some(tx), rx)
            }
        };
        if let Some(tx) = tx {
            let me = self.clone();
            let jid = jid.to_string();
            tokio::spawn(async move {
                let out = me.fetch(&jid, stale).await;
                me.inflight.lock().unwrap().remove(&jid);
                let _ = tx.send(out);
            });
        }
        rx.recv().await.ok().flatten()
    }

    async fn fetch(&self, jid: &str, stale: Option<Arc<Vec<u8>>>) -> Option<Arc<Vec<u8>>> {
        let _permit = self.gate.acquire().await.ok()?;
        if !self.wa.state().is_connected() {
            return stale;
        }
        let url = match self.wa.photo_url(jid, false).await {
            Err(_) => {
                self.failed.lock().unwrap().insert(jid.to_string(), now_ms());
                return stale;
            }
            Ok(None) => {
                let store = self.store.clone();
                let key = jid.to_string();
                let _ = tokio::task::spawn_blocking(move || store.set_photo(&key, None, None)).await;
                return None;
            }
            Ok(Some(u)) => u,
        };
        match download(url).await {
            Ok(bytes) => {
                let file = file_name(jid);
                let _ = tokio::fs::create_dir_all(&self.dir).await;
                if tokio::fs::write(self.dir.join(&file), &bytes).await.is_err() {
                    self.failed.lock().unwrap().insert(jid.to_string(), now_ms());
                    return stale;
                }
                let store = self.store.clone();
                let key = jid.to_string();
                let _ = tokio::task::spawn_blocking(move || store.set_photo(&key, Some(&file), None)).await;
                Some(Arc::new(bytes))
            }
            Err(_) => {
                self.failed.lock().unwrap().insert(jid.to_string(), now_ms());
                stale
            }
        }
    }

    /// Foto em tamanho cheio (sem cache); cai na miniatura se o WhatsApp não der a grande.
    pub async fn full(self: &Arc<Self>, jid: &str) -> Option<Arc<Vec<u8>>> {
        if let Some(url) = self.url(jid, true).await {
            if let Ok(bytes) = download(url).await {
                return Some(Arc::new(bytes));
            }
        }
        self.thumb(jid).await
    }
}

async fn download(url: String) -> anyhow::Result<Vec<u8>> {
    tokio::task::spawn_blocking(move || {
        static AGENT: std::sync::LazyLock<ureq::Agent> = std::sync::LazyLock::new(|| ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build().into());
        let mut res = AGENT.get(&url).call()?;
        Ok(res.body_mut().with_config().limit(20 * 1024 * 1024).read_to_vec()?)
    })
    .await?
}
