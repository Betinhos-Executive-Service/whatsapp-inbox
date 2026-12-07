//! Estado compartilhado do servidor e eventos ao vivo (SSE), porte de `server/app.ts`.

use std::sync::{Arc, RwLock};

use inbox_core::Store;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::prefs;

#[derive(Clone, Serialize, Debug)]
pub struct ConnectionState {
    pub status: String,
    pub qr: Option<String>,
    pub me: Option<Value>,
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub syncing: Option<bool>,
}

pub struct AppState {
    pub store: Arc<Store>,
    pub port: u16,
    pub token: String,
    pub dist_dir: std::path::PathBuf,
    pub data_dir: std::path::PathBuf,
    pub wa_disabled: bool,
    pub connection: RwLock<ConnectionState>,
    /// Eventos já serializados no formato SSE (`event: x\ndata: {...}\n\n`).
    pub events: broadcast::Sender<Arc<str>>,
}

pub type Shared = Arc<AppState>;

fn env_or_setting(store: &Store, env: &str, key: &str) -> Option<String> {
    std::env::var(env).ok().filter(|v| !v.is_empty()).or_else(|| store.get_setting(key).ok().flatten().filter(|v| !v.is_empty()))
}

impl AppState {
    pub fn broadcast(&self, event: &str, data: &impl Serialize) {
        if let Ok(body) = serde_json::to_string(data) {
            let _ = self.events.send(Arc::from(format!("event: {event}\ndata: {body}\n\n")));
        }
    }

    pub fn jev_key(&self) -> Option<String> {
        env_or_setting(&self.store, "JEV_API_KEY", "jev_api_key")
    }
    pub fn deepseek_key(&self) -> Option<String> {
        env_or_setting(&self.store, "DEEPSEEK_API_KEY", "deepseek_api_key")
    }
    pub fn groq_key(&self) -> Option<String> {
        env_or_setting(&self.store, "GROQ_API_KEY", "groq_api_key")
    }
    pub fn anthropic_key(&self) -> Option<String> {
        env_or_setting(&self.store, "ANTHROPIC_API_KEY", "anthropic_api_key")
    }
    fn setting(&self, key: &str) -> Option<String> {
        self.store.get_setting(key).ok().flatten()
    }
    pub fn auto_classify(&self) -> bool {
        self.setting("auto_classify").as_deref() != Some("0")
    }
    pub fn auto_transcribe_all(&self) -> bool {
        self.setting("auto_transcribe").as_deref() == Some("1")
    }
    pub fn auto_summarize(&self) -> bool {
        self.setting("auto_summarize").as_deref() == Some("1")
    }
    /// Quem classifica: Jev (padrão quando há chave) ou DeepSeek. Sem chave do escolhido, cai no outro.
    pub fn classifier(&self) -> &'static str {
        let wanted = if self.setting("classify_provider").as_deref() == Some("deepseek") { "deepseek" } else { "jev" };
        let (jev, ds) = (self.jev_key().is_some(), self.deepseek_key().is_some());
        match wanted {
            "jev" if !jev && ds => "deepseek",
            "deepseek" if !ds && jev => "jev",
            w => w,
        }
    }
    pub fn classifier_key(&self) -> Option<String> {
        if self.classifier() == "jev" { self.jev_key() } else { self.deepseek_key() }
    }

    pub fn connection_state(&self) -> ConnectionState {
        if self.wa_disabled {
            return ConnectionState {
                status: "desconectado".into(),
                qr: None,
                me: None,
                error: Some("WhatsApp desligado (WA_DISABLED=1).".into()),
                syncing: None,
            };
        }
        self.connection.read().unwrap().clone()
    }

    pub fn public_state(&self) -> Value {
        json!({
            "connection": self.connection_state(),
            "jev": {
                "configured": self.jev_key().is_some(),
                "fromEnv": std::env::var("JEV_API_KEY").is_ok_and(|v| !v.is_empty()),
                "autoClassify": self.auto_classify(),
            },
            "classifier": {
                "provider": self.classifier(),
                "configured": self.classifier_key().is_some(),
                "deepseekConfigured": self.deepseek_key().is_some(),
            },
            "groq": {
                "configured": self.groq_key().is_some(),
                "fromEnv": std::env::var("GROQ_API_KEY").is_ok_and(|v| !v.is_empty()),
                "autoTranscribe": self.auto_transcribe_all(),
                "autoSummarize": self.auto_summarize(),
            },
            "prefs": prefs::read(&self.store),
            "labels": self.store.list_labels().unwrap_or_default(),
        })
    }
}
