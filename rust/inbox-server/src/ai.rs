//! Ponto de ligação com a IA (classificação, resumo, transcrição, agente Claude, MCP e vigilância).
//! Essas partes não fazem parte deste servidor: a implementação padrão (`NoAi`) responde 501 nas rotas
//! e ignora os eventos. Quem portar a IA troca `app::make_ai`.

use std::collections::HashMap;

use async_trait::async_trait;
use inbox_core::wa::WaEvent;
use serde_json::Value;

use crate::app::Shared;
use crate::http::{ApiResult, HttpError};

/// Mensagem das rotas de IA enquanto não existe implementação.
pub const AI_NOT_PORTED: &str = "Recurso de IA ainda não portado para o servidor Rust.";

/// Rota de IA já validada no formato do Node (decodificada) e entregue ao gancho.
#[derive(Debug, Clone)]
pub struct AiCall {
    /// Nome da rota, p. ex. `chat.classify`, `ai.provider`, `transcribe.get`, `mcp.status`, `vigilancia.ciclo`.
    pub name: &'static str,
    pub jid: Option<String>,
    pub id: Option<String>,
    pub body: Value,
    pub query: HashMap<String, String>,
}

#[async_trait]
pub trait AiHooks: Send + Sync {
    /// Atende uma rota de IA/MCP/vigilância/transcrição.
    async fn handle(&self, app: &Shared, call: AiCall) -> ApiResult;
    /// Todo evento do WhatsApp, depois do servidor tratá-lo (classificação e transcrição automáticas, etc.).
    fn on_event(&self, _app: &Shared, _event: &WaEvent) {}
}

pub struct NoAi;

#[async_trait]
impl AiHooks for NoAi {
    async fn handle(&self, _app: &Shared, _call: AiCall) -> ApiResult {
        Err(HttpError::new(501, AI_NOT_PORTED))
    }
}
