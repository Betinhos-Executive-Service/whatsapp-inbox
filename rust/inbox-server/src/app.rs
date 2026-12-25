//! Estado compartilhado do servidor e eventos ao vivo (SSE), porte de `server/app.ts`.

use std::path::PathBuf;
use std::sync::Arc;

use inbox_ai::service::Ai;
use inbox_core::Store;
use inbox_core::wa::{ConnectionState as WaState, DisabledWa, WaClient};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::ai::McpSetup;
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
    /// Recursos de IA (classificação, transcrição, resumo, agente): ver `ai.rs`.
    pub ai: Arc<Ai>,
    /// Registro do servidor MCP no Claude Code e arquivo de descoberta (porta e token).
    pub mcp: Arc<McpSetup>,
    pub delivery: DeliveryLog,
    pub conn_log: PathBuf,
    pub media: MediaStore,
    pub photos: Arc<Photos>,
    /// Eventos já serializados no formato SSE (`event: x\ndata: {...}\n\n`).
    pub events: broadcast::Sender<Arc<str>>,
    /// Câmera do aparelho (prévia e chamada); `None` num servidor sem câmera.
    pub camera: Option<Arc<crate::camera::Preview>>,
    /// Bloqueio por senha, o mesmo em todas as contas do app.
    pub lock: Arc<crate::lock::AppLock>,
    /// Código das conversas trancadas, o mesmo em todas as contas do app.
    pub chat_lock: Arc<crate::chat_lock::ChatLock>,
    /// Pasta "Trancadas" desta conta: o período desbloqueado do app em que foi aberta (`folder_open`). Só na memória.
    pub folder: std::sync::Mutex<Option<u64>>,
}

pub type Shared = Arc<AppState>;

/// Comentário do SSE: a página e o desktop o ignoram.
pub const LOCKED_MARK: &str = ": trancada\n";

/// Cliente do WhatsApp: o `inbox-wa` (sessão em `data_dir/wa-rust`); com WA_DISABLED=1, `DisabledWa`
/// (as ações falham com o aviso de "iniciando").
pub fn make_wa(wa_disabled: bool, store: &Arc<Store>, data_dir: &std::path::Path, audio: Option<Arc<dyn inbox_core::call_audio::CallAudio>>, camera: Option<Arc<inbox_core::call_camera::SharedCamera>>) -> Arc<dyn WaClient> {
    if wa_disabled {
        return Arc::new(DisabledWa::new());
    }
    // Sem áudio do aparelho (servidor sozinho) não há chamadas: `calls_supported` fica falso.
    match audio {
        Some(audio) => Arc::new(inbox_wa::WhatsApp::with_audio(store.clone(), data_dir, audio, camera)),
        None => Arc::new(inbox_wa::WhatsApp::new(store.clone(), data_dir)),
    }
}

pub fn data_media_dir(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("media")
}

impl AppState {
    /// Ponto único de saída dos eventos: o de conversa trancada não sai com a pasta fechada e, com ela aberta, vai
    /// marcado para `http::events` não o entregar ao MCP.
    pub fn broadcast(&self, event: &str, data: &impl Serialize) {
        let (Ok(value), Ok(body)) = (serde_json::to_value(data), serde_json::to_string(data)) else { return };
        let mark = match self.about_locked(&value) {
            _ if event == "locked-folder" => LOCKED_MARK,
            false => "",
            // O aviso de que ela saiu da vista é o único que passa com a pasta fechada.
            true if event == "chat-hidden" || self.folder_open() => LOCKED_MARK,
            true => return,
        };
        let _ = self.events.send(Arc::from(format!("{mark}event: {event}\ndata: {body}\n\n")));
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

    /// Estado da tela: conexão, IA (`jev`, `classifier`, `groq`), preferências e etiquetas.
    pub fn public_state(&self) -> Value {
        let mut out = serde_json::Map::new();
        out.insert("connection".into(), json!(self.wa_state()));
        if let Value::Object(ai) = self.ai.state_fragment() {
            out.extend(ai);
        }
        out.insert("prefs".into(), json!(prefs::read(&self.store)));
        out.insert("labels".into(), json!(self.store.list_labels().unwrap_or_default()));
        Value::Object(out)
    }
}
