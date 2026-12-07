//! Estado compartilhado do servidor e eventos ao vivo (SSE), porte de `server/app.ts`.

use std::path::PathBuf;
use std::sync::Arc;

use inbox_core::Store;
use inbox_core::wa::{ConnectionState as WaState, DisabledWa, WaClient};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::ai::{AiHooks, NoAi};
use crate::dlog::DeliveryLog;
use crate::media::MediaStore;
use crate::photos::Photos;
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
    /// Cliente do WhatsApp (o `wa` do app.ts); `DisabledWa` com WA_DISABLED=1.
    pub wa: Arc<dyn WaClient>,
    /// Recursos de IA (classificação, transcrição, resumo, agente, vigilância, MCP): ver `ai.rs`.
    pub ai: Arc<dyn AiHooks>,
    pub delivery: DeliveryLog,
    pub conn_log: PathBuf,
    pub media: MediaStore,
    pub photos: Arc<Photos>,
    /// Eventos já serializados no formato SSE (`event: x\ndata: {...}\n\n`).
    pub events: broadcast::Sender<Arc<str>>,
}

pub type Shared = Arc<AppState>;

/// Ponto único de criação do cliente do WhatsApp: o `inbox-wa` entra aqui. Com WA_DISABLED=1 ou
/// enquanto não há cliente real, `DisabledWa` (ações falham com o aviso de "iniciando").
pub fn make_wa(_wa_disabled: bool, _store: &Arc<Store>, _data_dir: &std::path::Path) -> Arc<dyn WaClient> {
    Arc::new(DisabledWa::new())
}

/// Ponto único dos recursos de IA; o padrão responde 501 nas rotas de IA.
pub fn make_ai() -> Arc<dyn AiHooks> {
    Arc::new(NoAi)
}

pub fn data_media_dir(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("media")
}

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

    /// Estado como a tela recebe (`wa?.state ?? bootingState`; desligado com WA_DISABLED=1).
    pub fn wa_state(&self) -> WaState {
        if self.wa_disabled {
            WaState::disabled()
        } else if !self.wa.enabled() {
            WaState::booting()
        } else {
            self.wa.state()
        }
    }

    pub fn connection_state(&self) -> ConnectionState {
        let st = self.wa_state();
        let status = serde_json::to_value(&st.status).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
        ConnectionState { status, qr: st.qr, me: st.me.map(Value::String), error: st.error, syncing: st.syncing }
    }

    pub fn public_state(&self) -> Value {
        json!({
            "connection": self.wa_state(),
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
