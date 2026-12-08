//! IA no servidor: liga o `inbox_ai::service::Ai` ao resto do app (eventos da tela, preferências, mídia salva,
//! registro do MCP) e atende as rotas de IA, transcrição, agente e MCP de `server/http.ts`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Weak};

use anyhow::{Result, anyhow};
use async_trait::async_trait;
use axum::http::StatusCode;
use inbox_ai::agent::AgentStep;
use inbox_ai::claude::ClaudeOptions;
use inbox_ai::deepseek::DeepSeekOptions;
use inbox_ai::service::{Ai, AiHost, AiPrefs};
use inbox_core::Store;
use inbox_core::wa::WaClient;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::app::{AppState, Shared};
use crate::http::{ApiResult, HttpError, json, json_status};
use crate::mcp::{self, McpEntry};
use crate::schemas as sc;

/// Como o Claude Code abre o servidor MCP e onde ficam porta e token desta execução.
#[derive(Clone, Debug)]
pub struct McpSetup {
    /// `None` quando o executável atual não pode ser registrado (o botão avisa).
    pub entry: Option<McpEntry>,
    pub file: PathBuf,
}

/// Rota de IA já validada no formato do Node (decodificada), entregue a `handle`.
#[derive(Debug, Clone)]
pub struct AiCall {
    /// Nome da rota, p. ex. `chat.classify`, `ai.provider`, `transcribe.get`, `mcp.status`.
    pub name: &'static str,
    pub jid: Option<String>,
    pub id: Option<String>,
    pub body: Value,
    pub query: HashMap<String, String>,
}

/// O que a IA pede ao servidor. O estado só existe depois da IA (a IA entra nele), por isso o vínculo é tardio.
pub struct Host {
    app: OnceLock<Weak<AppState>>,
    events: broadcast::Sender<Arc<str>>,
    store: Arc<Store>,
    mcp: Arc<McpSetup>,
    cwd: PathBuf,
}

impl Host {
    /// Liga o servidor já montado (referência fraca: o estado é dono da IA).
    pub fn bind(&self, app: &Shared) {
        let _ = self.app.set(Arc::downgrade(app));
    }

    fn app(&self) -> Result<Shared> {
        self.app.get().and_then(Weak::upgrade).ok_or_else(|| anyhow!("Servidor encerrado."))
    }
}

#[async_trait]
impl AiHost for Host {
    fn emit(&self, event: &str, payload: Value) {
        let _ = self.events.send(Arc::from(format!("event: {event}\ndata: {payload}\n\n")));
    }

    fn prefs(&self) -> AiPrefs {
        let p = crate::prefs::read(&self.store);
        let on = |k: &str| p.get(k).and_then(Value::as_bool).unwrap_or(true);
        AiPrefs { use_ai_classify: on("useAiClassify"), use_claude_agent: on("useClaudeAgent"), use_persona: on("usePersona") }
    }

    async fn read_media(&self, jid: &str, id: &str) -> Result<(Vec<u8>, String)> {
        let app = self.app()?;
        let loaded = crate::actions::read_media(&app, jid, id, false).await?;
        Ok((loaded.bytes().await?, loaded.mimetype))
    }

    async fn ensure_mcp(&self, bin: &std::path::Path) -> Result<()> {
        if mcp::registered(bin, self.mcp.entry.as_ref(), &self.cwd).await {
            return Ok(());
        }
        mcp::register(self.mcp.entry.as_ref(), &self.cwd).await
    }
}

/// Cria a IA (e o `Host` a vincular depois). Com WhatsApp desligado a IA fica sem cliente (`SemWhatsApp`).
pub fn create(store: &Arc<Store>, data_dir: &std::path::Path, events: &broadcast::Sender<Arc<str>>, wa: &Arc<dyn WaClient>, wa_disabled: bool, mcp: &Arc<McpSetup>) -> (Arc<Ai>, Arc<Host>) {
    let host = Arc::new(Host { app: OnceLock::new(), events: events.clone(), store: store.clone(), mcp: mcp.clone(), cwd: data_dir.to_path_buf() });
    let ai = Arc::new(Ai::new(store.clone(), data_dir, host.clone(), (!wa_disabled).then(|| wa.clone())));
    (ai, host)
}

fn bad_gateway(e: impl std::fmt::Display) -> HttpError {
    HttpError::new(502, e.to_string())
}

async fn mcp_status(app: &Shared) -> Value {
    mcp::status(app.mcp.entry.as_ref(), &app.mcp.file, &app.data_dir).await
}

/// Atende uma rota de IA/MCP/transcrição (nomes em `routes.rs`).
pub async fn handle(app: &Shared, call: AiCall) -> ApiResult {
    let ai = &app.ai;
    let jid = call.jid.as_deref().unwrap_or("");
    let id = call.id.as_deref().unwrap_or("");
    let body = &call.body;
    match call.name {
        "mcp.status" => json(&mcp_status(app).await),
        "mcp.register" | "mcp.unregister" => {
            let done = if call.name == "mcp.register" { mcp::register(app.mcp.entry.as_ref(), &app.data_dir).await } else { mcp::unregister(&app.data_dir).await };
            done.map_err(bad_gateway)?;
            json(&mcp_status(app).await)
        }
        "agent.list" => json(&ai.agent_list().iter().map(|j| j.to_json()).collect::<Vec<_>>()),
        "ai.status" => json(&ai.state()),
        "ai.provider" => {
            ai.set_provider(&sc::ai_provider(body)?)?;
            json(&ai.state())
        }
        "ai.deepseek-model" => {
            ai.set_deepseek_model(&sc::ai_deepseek_model(body)?)?;
            json(&ai.state())
        }
        "ai.claude-model" => {
            ai.set_claude_model(&sc::ai_claude_model(body)?)?;
            json(&ai.state())
        }
        "ai.summary-model" => {
            ai.set_summary_model(&sc::ai_summary_model(body)?)?;
            json(&ai.state())
        }
        // O zod usa `.catch` em cada campo: o que não serve vira o padrão antes de gravar.
        "ai.claude-options" => {
            let options = sc::ai_options(body)?.map(|o| ClaudeOptions::parse(Some(&o.to_string())).to_json());
            ai.set_claude_options(options.as_ref())?;
            json(&ai.state())
        }
        "ai.deepseek-options" => {
            let options = sc::ai_options(body)?.map(|o| DeepSeekOptions::parse(Some(&o.to_string())).to_json());
            ai.set_deepseek_options(options.as_ref())?;
            json(&ai.state())
        }
        "ai.jev-context" => {
            ai.set_jev_context(sc::ai_jev_context(body)?)?;
            json(&ai.state())
        }
        "ai.instructions" => {
            ai.set_instructions(sc::ai_instructions(body)?.as_deref())?;
            json(&ai.state())
        }
        "transcribe.recording" => {
            let o = body.as_object();
            let data = o.and_then(|o| o.get("data")).and_then(Value::as_str).unwrap_or("");
            let mimetype = o.and_then(|o| o.get("mimetype")).and_then(Value::as_str).unwrap_or("audio/webm");
            let text = ai.transcribe_recording(sc::base64_lenient(data), mimetype).await.map_err(bad_gateway)?;
            json(&json!({ "text": text }))
        }
        "transcribe.summary" => {
            let force = sc::force(body)?.unwrap_or(false);
            let summary = ai.summarize_audio(jid, id, force).await.map_err(bad_gateway)?;
            json(&json!({ "summary": summary }))
        }
        "transcribe.get" => {
            let (text, summary) = ai.cached_transcript(jid, id).await;
            json(&json!({ "text": text, "summary": summary }))
        }
        "transcribe.run" => {
            let text = ai.transcribe(jid, id).await.map_err(bad_gateway)?;
            json(&json!({ "text": text }))
        }
        "translations.get" => json(&ai.cached_translations(jid).await),
        "translations.run" => {
            if app.store.get_message(jid, id)?.is_none() {
                return Err(HttpError::new(404, "Mensagem não encontrada."));
            }
            json(&ai.translate_message(jid, id).await.map_err(bad_gateway)?)
        }
        "chat-language" => {
            let (lang, fixed) = ai.chat_language(jid);
            json(&json!({ "lang": lang, "fixed": fixed }))
        }
        "translate" => {
            let (jid, text) = sc::translate(body)?;
            json(&ai.translate_outgoing(&jid, &text).await.map_err(bad_gateway)?)
        }
        "chat.draft" => {
            let own = sc::draft(body)?;
            json(&json!({ "text": ai.draft(jid, &own).await? }))
        }
        "chat.agent.start" => {
            let step = if sc::agent_step(body)? == "analisar" { AgentStep::Analisar } else { AgentStep::Agendar };
            Ok(json_status(StatusCode::ACCEPTED, &ai.start_agent(jid, step)?.to_json()))
        }
        "chat.agent.dismiss" => {
            ai.agent_dismiss(jid)?;
            json(&json!({ "ok": true }))
        }
        "chat.summary" => json(&ai.summarize(jid).await?),
        "chat.persona.get" => json(&json!({ "persona": ai.persona(jid, false).await? })),
        "chat.persona.refresh" => json(&json!({ "persona": ai.persona(jid, true).await? })),
        "chat.classify" => json(&ai.classify(jid).await?),
        other => Err(HttpError::new(404, format!("Rota de IA desconhecida: {other}"))),
    }
}
