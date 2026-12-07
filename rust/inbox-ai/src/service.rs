//! Fachada de IA e vigilância para o servidor: o que `server/app.ts` faz com `ai`, `classify`, `transcribe`,
//! o agente Claude e a vigilância. Lê as configurações do `Store` a cada chamada, como o TypeScript.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use async_trait::async_trait;
use inbox_core::inputs::AiUsageRow;
use inbox_core::types::{Chat, Message};
use inbox_core::{Store, wa::WaClient};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::task::JoinHandle;

use crate::agent::{self, Analysis, AnalysisResult, AGENT_MESSAGES, AgentStep, Scheduled};
use crate::claude::{CLAUDE_MODELS, Claude, ClaudeCfg, ClaudeOptions, DEFAULT_CLAUDE_MODEL, claude_api_id, is_claude_model};
use crate::deepseek::{DEEPSEEK_MODELS, DeepSeek, DeepSeekOptions, default_deepseek_model, is_deepseek_model};
use crate::groq::{self, GROQ_ENDPOINT};
use crate::http::new_client;
use crate::jev::{Classification, Jev, jev_model};
use crate::js::{now_ms, trim};
use crate::pricing::{DEFAULT_USD_BRL, Provider, TokenUsage, UsageKind, estimate_cost_usd};
use crate::prompts::{AudioSummary, DEFAULT_INSTRUCTIONS, PERSONA_WINDOW, PersonaRecord, Summary};
use crate::vigilancia::config::{ConfigLida, ler_config};
use crate::vigilancia::job::{Enviador, WaEnviador};
use crate::vigilancia::mensagem::MODELO as MODELO_VIGILANCIA;
use crate::vigilancia::{PatchVigilancia, ResultadoCiclo, StatusVigilancia, Vigilancia, aplicar_patch, criar_vigilancia};

/// Áudio curto não ganha resumo automático: a transcrição já basta.
pub const AUTO_SUMMARY_SECONDS: f64 = 15.0;
/// Espera depois da última mensagem antes de classificar (uma chamada por rajada).
pub const CLASSIFY_DELAY: Duration = Duration::from_millis(15_000);

/// Funções ligadas em Configurações › Geral › Funções (`readPrefs`).
#[derive(Clone, Copy, Debug, Default)]
pub struct AiPrefs {
    pub use_ai_classify: bool,
    pub use_claude_agent: bool,
    pub use_persona: bool,
}

/// O que a fachada pede ao servidor: eventos para a tela, preferências, mídia e o MCP no Claude Code.
#[async_trait]
pub trait AiHost: Send + Sync {
    /// `broadcast(evento, payload)` do servidor (eventos "chat", "agent", "ai", "transcript", "audio-status", "audio-summary").
    fn emit(&self, event: &str, payload: Value);
    fn prefs(&self) -> AiPrefs;
    /// `readMedia(jid, id)`: bytes e mimetype da mídia salva.
    async fn read_media(&self, jid: &str, id: &str) -> Result<(Vec<u8>, String)>;
    /// `mcpRegistered(bin)` e, se faltar, `registerMcp()`.
    async fn ensure_mcp(&self, bin: &std::path::Path) -> Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Classifier {
    Jev,
    Deepseek,
}

impl Classifier {
    pub fn provider(self) -> Provider {
        match self {
            Self::Jev => Provider::Jev,
            Self::Deepseek => Provider::Deepseek,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Jev => "jev",
            Self::Deepseek => "deepseek",
        }
    }
    fn nome(self) -> &'static str {
        match self {
            Self::Jev => "Jev",
            Self::Deepseek => "DeepSeek",
        }
    }
}

/// Quem resume de fato, e com qual modelo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// `Provider::Claude` ou `Provider::Deepseek`.
    pub provider: Provider,
    pub model: String,
}

#[derive(Clone, Debug)]
pub struct AgentJob {
    pub jid: String,
    pub step: AgentStep,
    /// "rodando", "pronto" ou "erro".
    pub status: &'static str,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub analysis: Option<Analysis>,
    pub scheduled: Option<Scheduled>,
    pub error: Option<String>,
}

impl AgentJob {
    pub fn to_json(&self) -> Value {
        let analysis = self.analysis.as_ref().map(|a| {
            let mut o = json!({ "resultado": a.resultado.as_str(), "resumo": a.resumo, "previa": a.previa, "os": a.os });
            if let Some(p) = &a.plano {
                o["plano"] = p.clone();
            }
            o
        });
        let scheduled = self.scheduled.as_ref().map(|s| json!({ "resultado": s.resultado.as_str(), "resumo": s.resumo, "os": s.os }));
        json!({
            "jid": self.jid,
            "step": step_str(self.step),
            "status": self.status,
            "startedAt": self.started_at,
            "finishedAt": self.finished_at,
            "analysis": analysis,
            "scheduled": scheduled,
            "error": self.error,
        })
    }
}

pub fn step_str(s: AgentStep) -> &'static str {
    match s {
        AgentStep::Analisar => "analisar",
        AgentStep::Agendar => "agendar",
    }
}

/// Dados extras gravados com o uso (`UsageExtra`).
#[derive(Clone, Debug, Default)]
pub struct UsageExtra {
    pub model: Option<String>,
    pub label: Option<String>,
    pub confidence: Option<f64>,
    pub needs_reply: Option<f64>,
    pub urgent: Option<f64>,
}

struct SemWhatsApp;

#[async_trait]
impl Enviador for SemWhatsApp {
    async fn enviar(&self, _jid: &str, _texto: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn conectado(&self) -> bool {
        false
    }
}

pub struct Ai {
    pub store: Arc<Store>,
    pub data_dir: PathBuf,
    pub host: Arc<dyn AiHost>,
    pub wa: Option<Arc<dyn WaClient>>,
    pub client: Client,
    pub jev: Jev,
    pub deepseek: DeepSeek,
    pub claude: Claude,
    pub groq_endpoint: String,
    /// Variáveis de ambiente (trocável nos testes).
    pub env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    /// Classificações uma por vez, na ordem de chegada.
    queue: tokio::sync::Mutex<()>,
    pending: Mutex<HashMap<String, JoinHandle<()>>>,
    jobs: Mutex<HashMap<String, AgentJob>>,
    vigilancia: Mutex<Option<Arc<Vigilancia>>>,
    remontagem: tokio::sync::Mutex<()>,
}

fn non_empty(v: Option<String>) -> Option<String> {
    v.filter(|s| !s.is_empty())
}

impl Ai {
    /// `data_dir` é a pasta de dados do app (`claude/`, `transcripts/`, `personas/` ficam nela).
    pub fn new(store: Arc<Store>, data_dir: impl Into<PathBuf>, host: Arc<dyn AiHost>, wa: Option<Arc<dyn WaClient>>) -> Self {
        let data_dir = data_dir.into();
        let client = new_client();
        Self {
            jev: Jev::new(client.clone()),
            deepseek: DeepSeek::new(client.clone()),
            claude: Claude::new(client.clone(), data_dir.join("claude")),
            groq_endpoint: GROQ_ENDPOINT.into(),
            env: Arc::new(|k| std::env::var(k).ok()),
            client,
            store,
            data_dir,
            host,
            wa,
            queue: tokio::sync::Mutex::new(()),
            pending: Mutex::new(HashMap::new()),
            jobs: Mutex::new(HashMap::new()),
            vigilancia: Mutex::new(None),
            remontagem: tokio::sync::Mutex::new(()),
        }
    }

    // ---- configurações (lidas a cada chamada)

    fn setting(&self, key: &str) -> Option<String> {
        self.store.get_setting(key).ok().flatten()
    }
    fn env_var(&self, key: &str) -> Option<String> {
        non_empty((self.env)(key))
    }
    pub fn deepseek_key(&self) -> Option<String> {
        self.env_var("DEEPSEEK_API_KEY").or_else(|| non_empty(self.setting("deepseek_api_key")))
    }
    pub fn anthropic_key(&self) -> Option<String> {
        self.env_var("ANTHROPIC_API_KEY").or_else(|| non_empty(self.setting("anthropic_api_key")))
    }
    pub fn groq_key(&self) -> Option<String> {
        self.env_var("GROQ_API_KEY").or_else(|| non_empty(self.setting("groq_api_key")))
    }
    pub fn jev_key(&self) -> Option<String> {
        self.env_var("JEV_API_KEY").or_else(|| non_empty(self.setting("jev_api_key")))
    }
    fn auto_transcribe_all(&self) -> bool {
        self.setting("auto_transcribe").as_deref() == Some("1")
    }
    fn auto_summarize(&self) -> bool {
        self.setting("auto_summarize").as_deref() == Some("1")
    }
    fn auto_classify(&self) -> bool {
        self.setting("auto_classify").as_deref() != Some("0")
    }
    /// A escolha da conversa vale mais que a global.
    pub fn should_auto_transcribe(&self, chat: &Chat) -> bool {
        self.groq_key().is_some()
            && match chat.auto_transcribe.as_deref() {
                Some(v) if !v.is_empty() => v == "on",
                _ => self.auto_transcribe_all(),
            }
    }
    pub fn deepseek_model(&self) -> String {
        self.setting("deepseek_model").filter(|m| is_deepseek_model(m)).unwrap_or_else(default_deepseek_model)
    }
    pub fn deepseek_options(&self) -> DeepSeekOptions {
        DeepSeekOptions::parse(self.setting("deepseek_options").as_deref())
    }
    pub fn claude_model(&self) -> String {
        self.setting("claude_model").filter(|m| is_claude_model(m)).unwrap_or_else(|| DEFAULT_CLAUDE_MODEL.into())
    }
    pub fn claude_options(&self) -> ClaudeOptions {
        ClaudeOptions::parse(self.setting("claude_options").as_deref())
    }
    /// "local" salvo de versões antigas cai na DeepSeek.
    pub fn provider(&self) -> Provider {
        if self.setting("ai_provider").as_deref() == Some("claude") { Provider::Claude } else { Provider::Deepseek }
    }
    fn claude_cfg(&self, model: &str) -> ClaudeCfg {
        ClaudeCfg { model: model.into(), options: self.claude_options(), api_key: self.anthropic_key() }
    }

    /// IA do resumo (conversa e áudio): "same" segue a do rascunho.
    pub fn summary_choice(&self) -> Value {
        let raw: Value = self.setting("summary_ai").and_then(|s| serde_json::from_str(&s).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
        let provider = match raw.get("provider").and_then(Value::as_str) {
            Some(p @ ("deepseek" | "claude")) => p,
            _ => "same",
        };
        let deepseek = raw.get("deepseekModel").and_then(Value::as_str).filter(|m| is_deepseek_model(m)).map(String::from).unwrap_or_else(|| self.deepseek_model());
        let claude = raw.get("claudeModel").and_then(Value::as_str).filter(|m| is_claude_model(m)).map(String::from).unwrap_or_else(|| self.claude_model());
        json!({ "provider": provider, "deepseekModel": deepseek, "claudeModel": claude })
    }
    pub fn summary_target(&self) -> Target {
        let c = self.summary_choice();
        let (p, d, cl) = (c["provider"].as_str().unwrap_or("same"), c["deepseekModel"].as_str().unwrap_or("").to_string(), c["claudeModel"].as_str().unwrap_or("").to_string());
        match p {
            "same" if self.provider() == Provider::Claude => Target { provider: Provider::Claude, model: self.claude_model() },
            "same" => Target { provider: Provider::Deepseek, model: self.deepseek_model() },
            "claude" => Target { provider: Provider::Claude, model: cl },
            _ => Target { provider: Provider::Deepseek, model: d },
        }
    }
    pub fn ai_instructions(&self) -> String {
        non_empty(self.setting("ai_instructions")).unwrap_or_else(|| DEFAULT_INSTRUCTIONS.into())
    }
    pub fn jev_context(&self) -> usize {
        match self.setting("jev_context").as_deref().map(trim).map(|s| if s.is_empty() { Some(0.0) } else { s.parse::<f64>().ok() }) {
            Some(Some(n)) if n.fract() == 0.0 && (10.0..=100.0).contains(&n) => n as usize,
            _ => 30,
        }
    }
    /// Quem classifica: Jev (padrão quando há chave) ou DeepSeek. Sem chave do escolhido, cai no outro.
    pub fn classifier(&self) -> Classifier {
        let wanted = if self.setting("classify_provider").as_deref() == Some("deepseek") { Classifier::Deepseek } else { Classifier::Jev };
        if wanted == Classifier::Jev && self.jev_key().is_none() && self.deepseek_key().is_some() {
            return Classifier::Deepseek;
        }
        if wanted == Classifier::Deepseek && self.deepseek_key().is_none() && self.jev_key().is_some() {
            return Classifier::Jev;
        }
        wanted
    }
    fn classifier_key(&self) -> Option<String> {
        if self.classifier() == Classifier::Jev { self.jev_key() } else { self.deepseek_key() }
    }
    fn usd_brl(&self) -> f64 {
        match self.setting("usd_brl").and_then(|s| trim(&s).parse::<f64>().ok()) {
            Some(n) if n != 0.0 && n.is_finite() => n,
            _ => DEFAULT_USD_BRL,
        }
    }

    // ---- estado para a tela

    /// `aiState()` (GET `/api/ai` e evento "ai").
    pub fn state(&self) -> Value {
        let claude_opts = self.claude_options();
        let plan_found = self.claude.has_bin();
        json!({
            "provider": self.provider().as_str(),
            "deepseek": {
                "configured": self.deepseek_key().is_some(),
                "fromEnv": self.env_var("DEEPSEEK_API_KEY").is_some(),
                "model": self.deepseek_model(),
                "models": DEEPSEEK_MODELS.iter().map(|(id, name, hint)| json!({ "id": id, "name": name, "hint": hint })).collect::<Vec<_>>(),
                "options": self.deepseek_options().to_json(),
                "defaults": DeepSeekOptions::default().to_json(),
            },
            "claude": {
                "configured": if claude_opts.backend == crate::claude::Backend::Api { self.anthropic_key().is_some() } else { plan_found },
                "planFound": plan_found,
                "apiConfigured": self.anthropic_key().is_some(),
                "apiFromEnv": self.env_var("ANTHROPIC_API_KEY").is_some(),
                "model": self.claude_model(),
                "models": CLAUDE_MODELS.iter().map(|(id, name, hint)| json!({ "id": id, "name": name, "hint": hint })).collect::<Vec<_>>(),
                "folder": self.data_dir.join("claude").to_string_lossy(),
                "options": claude_opts.to_json(),
                "defaults": ClaudeOptions::default().to_json(),
            },
            "jev": { "contextMessages": self.jev_context() },
            "summary": self.summary_choice(),
            "instructions": self.ai_instructions(),
            "customInstructions": non_empty(self.setting("ai_instructions")).is_some(),
        })
    }

    /// Trechos de IA do `publicState()`: `jev`, `classifier` e `groq`.
    pub fn state_fragment(&self) -> Value {
        json!({
            "jev": { "configured": self.jev_key().is_some(), "fromEnv": self.env_var("JEV_API_KEY").is_some(), "autoClassify": self.auto_classify() },
            "classifier": { "provider": self.classifier().as_str(), "configured": self.classifier_key().is_some(), "deepseekConfigured": self.deepseek_key().is_some() },
            "groq": { "configured": self.groq_key().is_some(), "fromEnv": self.env_var("GROQ_API_KEY").is_some(), "autoTranscribe": self.auto_transcribe_all(), "autoSummarize": self.auto_summarize() },
        })
    }

    /// Reenvia o estado de IA à tela (evento "ai").
    pub fn broadcast_state(&self) {
        self.host.emit("ai", self.state());
    }

    fn emit_chat(&self, jid: &str) {
        if let Ok(Some(chat)) = self.store.get_chat(jid)
            && let Ok(v) = serde_json::to_value(&chat)
        {
            self.host.emit("chat", v);
        }
    }

    // ---- gastos

    fn claude_usage_model(&self, alias: &str) -> String {
        if self.claude_options().backend == crate::claude::Backend::Api && is_claude_model(alias) { claude_api_id(alias).into() } else { format!("claude-{alias}") }
    }

    /// `recordUsage`: grava a chamada (inclusive falha, sem tokens) e avisa a tela.
    pub fn record_usage(&self, provider: Provider, kind: UsageKind, jid: Option<&str>, usage: Option<TokenUsage>, extra: UsageExtra) {
        let at = now_ms();
        let u = usage.unwrap_or_default();
        let model = match (&extra.model, provider) {
            (Some(m), Provider::Claude) => self.claude_usage_model(m),
            (Some(m), _) => m.clone(),
            (None, Provider::Deepseek) => self.deepseek_model(),
            (None, Provider::Claude) => self.claude_usage_model(&self.claude_model()),
            (None, Provider::Jev) => jev_model(),
            (None, p) => p.as_str().into(),
        };
        let row = AiUsageRow {
            at,
            provider: provider.as_str().into(),
            kind: kind.as_str().into(),
            chat_jid: jid.map(String::from),
            cost_usd: estimate_cost_usd(provider, u, at, Some(&model)),
            model,
            usage: u.into(),
            label: extra.label,
            confidence: extra.confidence,
            needs_reply: extra.needs_reply,
            urgent: extra.urgent,
            ok: usage.is_some(),
        };
        if let Err(e) = self.store.record_ai_usage(&row) {
            eprintln!("IA: falha ao gravar o uso: {e}");
        }
        if let Some(jid) = jid {
            self.emit_chat(jid);
        }
    }

    /// Executa a geração e registra tokens; em falha registra a chamada sem tokens e repassa o erro.
    async fn tracked<T, F, Fut>(&self, provider: Provider, kind: UsageKind, jid: &str, model: Option<&str>, f: F) -> Result<T>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<(T, TokenUsage)>>,
    {
        let extra = || UsageExtra { model: model.map(String::from), ..Default::default() };
        match f().await {
            Ok((out, usage)) => {
                self.record_usage(provider, kind, Some(jid), Some(usage), extra());
                Ok(out)
            }
            Err(e) => {
                self.record_usage(provider, kind, Some(jid), None, extra());
                Err(e)
            }
        }
    }

    fn require_deepseek_key(&self) -> Result<String> {
        self.deepseek_key().ok_or_else(|| anyhow!("Cole a chave da DeepSeek em Configurações › IA."))
    }

    // ---- conversa

    /// Áudio já transcrito entra no contexto da IA como texto ("[Áudio] ..."), não só como "[Áudio]".
    pub async fn with_transcripts(&self, jid: &str, messages: Vec<Message>) -> Vec<Message> {
        let dir = self.data_dir.join("transcripts");
        let mut out = Vec::with_capacity(messages.len());
        for mut m in messages {
            if m.media.as_ref().and_then(|x| x.get("type")).and_then(Value::as_str) == Some("audio")
                && let Some(text) = groq::cached_transcript(&dir, jid, &m.id).await
                && !trim(&text).is_empty()
            {
                m.kind = "text".into();
                m.text = format!("[Áudio] {}", trim(&text));
            }
            out.push(m);
        }
        out
    }

    async fn chat_or_throw(&self, jid: &str, who: Provider) -> Result<(Chat, Vec<Message>)> {
        let chat = self.store.get_chat(jid)?.ok_or_else(|| anyhow!("Conversa não encontrada."))?;
        // Cada IA recebe a sua janela de mensagens (Configurações › IA).
        let window = if who == Provider::Claude { self.claude_options().context_messages } else { self.deepseek_options().context_messages };
        let messages = self.with_transcripts(jid, self.store.list_messages(jid, None, window)?).await;
        if !messages.iter().any(|m| m.kind == "text") {
            bail!("A conversa não tem texto suficiente.");
        }
        Ok((chat, messages))
    }

    // ---- classificação

    /// Classifica a conversa agora (fila de uma por vez). Substitui `classify` de `app.ts`.
    pub async fn classify(&self, jid: &str) -> Result<Option<Chat>> {
        let _turn = self.queue.lock().await;
        let which = self.classifier();
        let key = self.classifier_key();
        if !self.host.prefs().use_ai_classify {
            bail!("A classificação por IA está desligada em Configurações › Geral › Funções.");
        }
        let Some(key) = key else { bail!("Configure a chave do Jev ou da DeepSeek em Configurações › IA.") };
        let chat = self.store.get_chat(jid)?.ok_or_else(|| anyhow!("Conversa não encontrada."))?;
        let result = self.classify_chat(which, &key, &chat).await;
        let out = match result {
            Ok(r) => r,
            Err(error) => {
                let message = format!("{} não classificou: {error}", which.nome());
                self.record_usage(which.provider(), UsageKind::Classificar, Some(jid), None, UsageExtra::default());
                let _ = self.store.save_classification_error(jid, &message);
                self.emit_chat(jid);
                bail!(message);
            }
        };
        self.emit_chat(jid);
        Ok(out)
    }

    async fn classify_chat(&self, which: Classifier, key: &str, chat: &Chat) -> Result<Option<Chat>> {
        let jid = chat.jid.as_str();
        let opts = self.deepseek_options();
        let limit = if which == Classifier::Deepseek { opts.context_messages } else { self.jev_context() as i64 };
        let messages = self.with_transcripts(jid, self.store.list_messages(jid, None, limit)?).await;
        let labels = self.store.list_labels()?;
        let examples = self.store.label_examples(jid, 10)?;
        let (result, usage): (Classification, TokenUsage) = if which == Classifier::Jev {
            self.jev.classify(key, &chat.name, &messages, &labels, &examples, self.jev_context(), chat.is_group).await?
        } else {
            self.deepseek.classify(key, &self.deepseek_model(), &opts, &chat.name, &messages, &labels, &examples, chat.is_group).await?
        };
        self.record_usage(
            which.provider(),
            UsageKind::Classificar,
            Some(jid),
            Some(usage),
            UsageExtra { model: None, label: Some(result.label.clone()), confidence: Some(result.confidence), needs_reply: Some(result.needs_reply), urgent: Some(result.urgent) },
        );
        Ok(self.store.save_classification(jid, &result.to_core(), None)?)
    }

    /// Espera a pessoa terminar de mandar mensagens antes de classificar (uma chamada por rajada).
    pub fn schedule_classify(self: &Arc<Self>, jid: &str) {
        if self.classifier_key().is_none() || !self.auto_classify() || !self.host.prefs().use_ai_classify {
            return;
        }
        let mut pending = self.pending.lock().unwrap();
        if let Some(old) = pending.remove(jid) {
            old.abort();
        }
        let this = self.clone();
        let key = jid.to_string();
        pending.insert(
            jid.to_string(),
            tokio::spawn(async move {
                tokio::time::sleep(CLASSIFY_DELAY).await;
                this.pending.lock().unwrap().remove(&key);
                let _ = this.classify(&key).await;
            }),
        );
    }

    /// Cancela os agendamentos de classificação e para a vigilância (fechamento do servidor).
    pub async fn shutdown(&self) {
        for (_, h) in self.pending.lock().unwrap().drain() {
            h.abort();
        }
        let v = self.vigilancia.lock().unwrap().clone();
        if let Some(v) = v {
            v.parar().await;
        }
    }

    // ---- rascunho, resumo, perfil

    /// POST `/api/chats/:jid/ai-draft` (`ai.draft`).
    pub async fn draft(&self, jid: &str, own: &str) -> Result<String> {
        let (chat, messages) = self.chat_or_throw(jid, self.provider()).await?;
        let p = self.provider();
        let instructions = self.ai_instructions();
        self.tracked(p, UsageKind::Rascunho, jid, None, || async {
            if p == Provider::Claude {
                self.claude.draft(&self.claude_cfg(&self.claude_model()), &chat.name, &messages, &instructions, own).await
            } else {
                let key = self.require_deepseek_key()?;
                self.deepseek.draft(&key, &self.deepseek_model(), &self.deepseek_options(), &chat.name, &messages, &instructions, own).await
            }
        })
        .await
    }

    /// POST `/api/chats/:jid/ai-summary` (`ai.summarize`).
    pub async fn summarize(&self, jid: &str) -> Result<Summary> {
        let target = self.summary_target();
        let (chat, messages) = self.chat_or_throw(jid, target.provider).await?;
        self.tracked(target.provider, UsageKind::Resumo, jid, Some(&target.model), || async {
            if target.provider == Provider::Claude {
                self.claude.summarize(&self.claude_cfg(&target.model), &chat.name, &messages).await
            } else {
                let key = self.require_deepseek_key()?;
                self.deepseek.summarize(&key, &target.model, &self.deepseek_options(), &chat.name, &messages).await
            }
        })
        .await
    }

    /// Perfil da pessoa: sem `force`, só devolve o guardado; com `force`, gera e guarda (`ai.persona`).
    pub async fn persona(&self, jid: &str, force: bool) -> Result<Option<Value>> {
        let dir = self.data_dir.join("personas");
        let cached = groq::cached_audio_summary(&dir, jid, "persona").await;
        if !force {
            return Ok(cached);
        }
        if !self.host.prefs().use_persona {
            bail!("O perfil por IA está desligado em Configurações › Geral › Funções.");
        }
        let chat = self.store.get_chat(jid)?.ok_or_else(|| anyhow!("Conversa não encontrada."))?;
        let all = self.with_transcripts(jid, self.store.list_messages(jid, None, PERSONA_WINDOW.messages as i64)?).await;
        let messages: Vec<Message> = all.into_iter().filter(|m| !trim(&m.text).is_empty()).collect();
        if messages.iter().filter(|m| !m.from_me).count() < 3 {
            bail!("Ainda há poucas mensagens desta pessoa para montar um perfil.");
        }
        let target = self.summary_target();
        let persona = self
            .tracked(target.provider, UsageKind::Resumo, jid, Some(&target.model), || async {
                if target.provider == Provider::Claude {
                    self.claude.persona(&self.claude_cfg(&target.model), &chat.name, &messages).await
                } else {
                    let key = self.require_deepseek_key()?;
                    self.deepseek.persona(&key, &target.model, &self.deepseek_options(), &chat.name, &messages).await
                }
            })
            .await?;
        let record = PersonaRecord {
            resumo: persona.resumo,
            trabalho: persona.trabalho,
            comportamento: persona.comportamento,
            personalidade: persona.personalidade,
            pagamento: persona.pagamento,
            atencao: persona.atencao,
            at: now_ms(),
            messages: messages.len(),
        };
        let value = serde_json::to_value(&record)?;
        groq::save_audio_summary(&dir, jid, "persona", &value).await?;
        Ok(Some(value))
    }

    // ---- áudio

    /// Texto do áudio: do cache, ou transcreve na Groq e guarda (`transcribe`).
    pub async fn transcribe(&self, jid: &str, id: &str) -> Result<String> {
        let dir = self.data_dir.join("transcripts");
        if let Some(cached) = groq::cached_transcript(&dir, jid, id).await {
            return Ok(cached);
        }
        let Some(key) = self.groq_key() else { bail!("Configure a chave da Groq em Configurações › IA para transcrever áudios.") };
        let (body, mimetype) = self.host.read_media(jid, id).await?;
        if !mimetype.starts_with("audio/") {
            bail!("Esta mensagem não é um áudio.");
        }
        let text = groq::transcribe_audio(&self.client, &self.groq_endpoint, &key, body, &mimetype).await?;
        groq::save_transcript(&dir, jid, id, &text).await?;
        Ok(text)
    }

    /// Transcrição de uma gravação avulsa, sem cache (`transcribeRecording`).
    pub async fn transcribe_recording(&self, body: Vec<u8>, mimetype: &str) -> Result<String> {
        let Some(key) = self.groq_key() else { bail!("Configure a chave da Groq em Configurações › IA para transcrever.") };
        groq::transcribe_audio(&self.client, &self.groq_endpoint, &key, body, mimetype).await
    }

    /// Texto e resumo já guardados do áudio (`cachedTranscript` da API).
    pub async fn cached_transcript(&self, jid: &str, id: &str) -> (Option<String>, Option<Value>) {
        let dir = self.data_dir.join("transcripts");
        tokio::join!(groq::cached_transcript(&dir, jid, id), groq::cached_audio_summary(&dir, jid, id))
    }

    /// Resumo organizado do áudio, pela IA escolhida para resumo (`summarizeAudio`).
    pub async fn summarize_audio(self: &Arc<Self>, jid: &str, id: &str, force: bool) -> Result<AudioSummary> {
        let dir = self.data_dir.join("transcripts");
        if !force
            && let Some(cached) = groq::cached_audio_summary(&dir, jid, id).await
            && let Ok(summary) = serde_json::from_value::<AudioSummary>(cached)
        {
            return Ok(summary);
        }
        let transcript = self.transcribe(jid, id).await?;
        if trim(&transcript).is_empty() {
            bail!("O áudio não tem fala reconhecida para resumir.");
        }
        let name = self.store.get_chat(jid)?.map(|c| c.name).unwrap_or_else(|| "o contato".into());
        let target = self.summary_target();
        let summary = self
            .tracked(target.provider, UsageKind::Resumo, jid, Some(&target.model), || async {
                if target.provider == Provider::Claude {
                    self.claude.summarize_audio(&self.claude_cfg(&target.model), &name, &transcript).await
                } else {
                    let key = self.require_deepseek_key()?;
                    self.deepseek.summarize_audio(&key, &target.model, &self.deepseek_options(), &name, &transcript).await
                }
            })
            .await?;
        groq::save_audio_summary(&dir, jid, id, &serde_json::to_value(&summary)?).await?;
        self.apply_audio_summary(jid, id, &summary);
        Ok(summary)
    }

    /// O resumo vira prévia da conversa ("Áudio: assunto") e, se for alta, sobe a prioridade da conversa.
    fn apply_audio_summary(self: &Arc<Self>, jid: &str, id: &str, summary: &AudioSummary) {
        let _ = self.store.set_audio_preview(jid, id, &format!("Áudio: {}", summary.assunto));
        if summary.prioridade == crate::jev::Priority::Alta {
            let reason = if summary.motivo.is_empty() { format!("Áudio: {}", summary.assunto) } else { summary.motivo.clone() };
            if !self.store.raise_priority(jid, &reason).unwrap_or(false) {
                self.schedule_classify(jid);
            }
        }
        self.emit_chat(jid);
    }

    /// Transcrição automática do áudio e, se longo, o resumo; a tela acompanha pelos eventos.
    pub async fn auto_transcribe(self: &Arc<Self>, chat: &Chat, message: &Message) {
        let reference = json!({ "chatJid": chat.jid, "id": message.id });
        let with = |extra: (&str, Value)| {
            let mut v = reference.clone();
            v[extra.0] = extra.1;
            v
        };
        let text = match self.transcribe(&chat.jid, &message.id).await {
            Ok(t) => t,
            Err(e) => return eprintln!("Transcrição automática falhou: {e}"),
        };
        self.host.emit("transcript", with(("text", json!(text))));
        let seconds = message.media.as_ref().and_then(|m| m.get("seconds")).and_then(Value::as_f64).unwrap_or(0.0);
        if trim(&text).is_empty() || !self.auto_summarize() || seconds < AUTO_SUMMARY_SECONDS {
            return;
        }
        self.host.emit("audio-status", with(("state", json!("summarizing"))));
        match self.summarize_audio(&chat.jid, &message.id, false).await {
            Ok(summary) => self.host.emit("audio-summary", with(("summary", serde_json::to_value(&summary).unwrap_or(Value::Null)))),
            Err(e) => {
                self.host.emit("audio-status", with(("state", json!("idle"))));
                eprintln!("Resumo automático falhou: {e}");
            }
        }
    }

    // ---- agente do botão Claude

    pub fn agent_list(&self) -> Vec<AgentJob> {
        self.jobs.lock().unwrap().values().cloned().collect()
    }

    pub fn agent_dismiss(&self, jid: &str) -> Result<()> {
        let mut jobs = self.jobs.lock().unwrap();
        if jobs.get(jid).is_some_and(|j| j.status == "rodando") {
            bail!("Espere o Claude terminar.");
        }
        jobs.remove(jid);
        drop(jobs);
        self.host.emit("agent", json!({ "jid": jid, "job": Value::Null }));
        Ok(())
    }

    fn set_agent_job(&self, job: AgentJob) {
        self.jobs.lock().unwrap().insert(job.jid.clone(), job.clone());
        self.host.emit("agent", json!({ "jid": job.jid, "job": job.to_json() }));
    }

    /// Começa a análise ou o agendamento em segundo plano (`startAgent`); devolve o job "rodando".
    pub fn start_agent(self: &Arc<Self>, jid: &str, step: AgentStep) -> Result<AgentJob> {
        // Desligado em Configurações: o servidor também recusa (não só a tela esconde o botão).
        if !self.host.prefs().use_claude_agent {
            bail!("O botão Claude está desligado em Configurações › Geral › Funções.");
        }
        let chat = self.store.get_chat(jid)?.ok_or_else(|| anyhow!("Conversa não encontrada."))?;
        let current = self.jobs.lock().unwrap().get(jid).cloned();
        if current.as_ref().is_some_and(|c| c.status == "rodando") {
            bail!("O Claude já está trabalhando nesta conversa.");
        }
        // Agendar só com a análise que a pessoa acabou de conferir na tela.
        let analysis = match &current {
            Some(c) if step == AgentStep::Agendar && c.step == AgentStep::Analisar && c.status == "pronto" => c.analysis.clone(),
            _ => None,
        };
        if step == AgentStep::Agendar && !analysis.as_ref().is_some_and(|a| matches!(a.resultado, AnalysisResult::Pronto | AnalysisResult::JaExistia)) {
            bail!("Peça ao Claude para analisar a conversa antes de agendar.");
        }
        let job = AgentJob { jid: jid.into(), step, status: "rodando", started_at: now_ms(), finished_at: None, analysis: analysis.clone(), scheduled: None, error: None };
        self.set_agent_job(job.clone());
        let this = self.clone();
        let started = job.clone();
        tokio::spawn(async move {
            let outcome = this.run_agent(&chat, step, analysis).await;
            let mut done = started;
            done.finished_at = Some(now_ms());
            match outcome {
                Ok((a, s)) => {
                    done.status = "pronto";
                    if a.is_some() {
                        done.analysis = a;
                    }
                    done.scheduled = s;
                }
                Err(e) => {
                    done.status = "erro";
                    done.error = Some(e.to_string());
                }
            }
            this.set_agent_job(done);
        });
        Ok(job)
    }

    async fn run_agent(&self, chat: &Chat, step: AgentStep, analysis: Option<Analysis>) -> Result<(Option<Analysis>, Option<Scheduled>)> {
        let Some(bin) = self.claude.bin_path() else { bail!("Claude Code não encontrado neste PC. Instale e faça login com `claude` no terminal.") };
        // O agente lê e propõe pela conversa com o MCP deste app: registra se ainda não estiver.
        self.host.ensure_mcp(&bin).await?;
        let cfg = self.claude_cfg(&self.claude_model());
        let tools = agent::agent_tools(step);
        if step == AgentStep::Analisar {
            let messages = self.with_transcripts(&chat.jid, self.store.list_messages(&chat.jid, None, AGENT_MESSAGES as i64)?).await;
            let (text, _) = self.claude.agent(&cfg, &agent::analyze_prompt(chat, &messages, now_ms()), &tools).await?;
            Ok((Some(agent::parse_analysis(&text)?), None))
        } else {
            let analysis = analysis.ok_or_else(|| anyhow!("Peça ao Claude para analisar a conversa antes de agendar."))?;
            let (text, _) = self.claude.agent(&cfg, &agent::schedule_prompt(chat, &analysis, now_ms()), &tools).await?;
            Ok((None, Some(agent::parse_scheduled(&text)?)))
        }
    }

    // ---- ajustes (PUT/POST das rotas de IA)

    /// GET `/api/ai/usage`.
    pub fn usage(&self, days: Option<i64>, provider: Option<&str>) -> Result<inbox_core::inputs::AiUsageSummary> {
        Ok(self.store.ai_usage_summary(days.map(|d| now_ms() - d * 86_400_000), self.usd_brl(), provider)?)
    }
    pub fn set_usd_brl(&self, rate: Option<f64>) -> Result<()> {
        self.store.set_setting("usd_brl", rate.map(crate::js::fmt_num).as_deref())
    }
    pub fn set_provider(&self, provider: &str) -> Result<()> {
        self.store.set_setting("ai_provider", Some(provider))?;
        self.broadcast_state();
        Ok(())
    }
    pub fn set_deepseek_model(&self, model: &str) -> Result<()> {
        self.store.set_setting("deepseek_model", Some(model))?;
        self.broadcast_state();
        Ok(())
    }
    pub fn set_claude_model(&self, model: &str) -> Result<()> {
        self.store.set_setting("claude_model", Some(model))?;
        self.broadcast_state();
        Ok(())
    }
    /// Junta `choice` (campos de `provider`, `deepseekModel`, `claudeModel`) à escolha atual.
    pub fn set_summary_model(&self, choice: &Value) -> Result<()> {
        let mut current = self.summary_choice();
        if let (Some(c), Some(n)) = (current.as_object_mut(), choice.as_object()) {
            for (k, v) in n {
                c.insert(k.clone(), v.clone());
            }
        }
        self.store.set_setting("summary_ai", Some(&current.to_string()))?;
        self.broadcast_state();
        Ok(())
    }
    pub fn set_deepseek_options(&self, options: Option<&Value>) -> Result<()> {
        self.store.set_setting("deepseek_options", options.map(|o| o.to_string()).as_deref())?;
        self.broadcast_state();
        Ok(())
    }
    pub fn set_claude_options(&self, options: Option<&Value>) -> Result<()> {
        self.store.set_setting("claude_options", options.map(|o| o.to_string()).as_deref())?;
        self.broadcast_state();
        Ok(())
    }
    pub fn set_jev_context(&self, n: Option<i64>) -> Result<()> {
        self.store.set_setting("jev_context", n.map(|v| v.to_string()).as_deref())?;
        self.broadcast_state();
        Ok(())
    }
    pub fn set_instructions(&self, text: Option<&str>) -> Result<()> {
        let t = text.map(trim).filter(|t| !t.is_empty());
        self.store.set_setting("ai_instructions", t)?;
        self.broadcast_state();
        Ok(())
    }

    // ---- vigilância

    fn config_vigilancia(&self) -> ConfigLida {
        let store = self.store.clone();
        let env = self.env.clone();
        ler_config(&move |k| store.get_setting(k).ok().flatten(), &move |k| env(k))
    }

    fn enviador(&self) -> Arc<dyn Enviador> {
        match &self.wa {
            Some(wa) => Arc::new(WaEnviador(wa.clone())),
            None => Arc::new(SemWhatsApp),
        }
    }

    /// Grava direto (sem `record_usage`): o modelo já é o ID da API.
    fn registrar_uso_vigilancia(store: &Store, usage: Option<TokenUsage>, ok: bool) {
        let at = now_ms();
        let u = usage.unwrap_or_default();
        let row = AiUsageRow {
            at,
            provider: "claude".into(),
            kind: "vigilancia".into(),
            chat_jid: store.get_setting("vigilancia_grupo_jid").ok().flatten(),
            model: MODELO_VIGILANCIA.into(),
            usage: u.into(),
            cost_usd: if usage.is_some() { estimate_cost_usd(Provider::Claude, u, at, Some(MODELO_VIGILANCIA)) } else { 0.0 },
            label: None,
            confidence: None,
            needs_reply: None,
            urgent: None,
            ok,
        };
        if let Err(e) = store.record_ai_usage(&row) {
            eprintln!("Vigilância: falha ao gravar o uso: {e}");
        }
    }

    /// Para o job atual e sobe outro com a configuração de agora (só uma remontagem por vez); `montarVigilancia`.
    pub async fn montar_vigilancia(self: &Arc<Self>) {
        let _turn = self.remontagem.lock().await;
        let antiga = self.vigilancia.lock().unwrap().take();
        if let Some(v) = antiga {
            v.parar().await;
        }
        let this = self.clone();
        let chave: Arc<dyn Fn() -> Option<String> + Send + Sync> = Arc::new(move || this.anthropic_key());
        let store = self.store.clone();
        let registrar: crate::vigilancia::job::RegistrarUso = Arc::new(move |usage, ok| Self::registrar_uso_vigilancia(&store, usage, ok));
        let env = self.env.clone();
        let nova = criar_vigilancia(self.client.clone(), self.store.clone(), &move |k| env(k), chave, self.enviador(), Some(registrar), Arc::new(|m| eprintln!("{m}")));
        if let Some(v) = &nova
            && self.setting("vigilancia_ativa").as_deref() == Some("1")
        {
            v.iniciar();
        }
        *self.vigilancia.lock().unwrap() = nova;
    }

    /// GET `/api/vigilancia` (`vigilanciaStatus`).
    pub fn vigilancia_status(&self) -> StatusVigilancia {
        let c = self.config_vigilancia();
        let v = self.vigilancia.lock().unwrap().clone();
        let grupos = self.store.list_chats(5000).unwrap_or_default().into_iter().filter(|ch| ch.is_group).map(|ch| (ch.jid, ch.name)).collect();
        StatusVigilancia {
            ativa: c.ativa,
            em_execucao: v.as_ref().is_some_and(|v| v.em_execucao()),
            faltando: c.faltando.clone(),
            grupo_jid: c.valores.grupo_jid.clone(),
            grupos,
            margem_min: c.valores.margem_min,
            janela_min: c.valores.janela_min,
            cadencia_min: c.valores.cadencia_min,
            ensaio: c.valores.ensaio,
            segredos: (self.anthropic_key().is_some(), c.dataverse.is_some(), c.infleet_token.is_some(), c.tomtom_key.is_some()),
            ultimo: v.and_then(|v| v.ultimo()),
        }
    }

    /// PUT `/api/vigilancia` (`vigilanciaSalvar`).
    pub async fn vigilancia_salvar(self: &Arc<Self>, patch: &PatchVigilancia) -> Result<StatusVigilancia> {
        let mut erro: Option<anyhow::Error> = None;
        aplicar_patch(
            &mut |k, v| {
                if let Err(e) = self.store.set_setting(k, v) {
                    erro.get_or_insert(e);
                }
            },
            patch,
        );
        if let Some(e) = erro {
            return Err(e);
        }
        self.montar_vigilancia().await;
        Ok(self.vigilancia_status())
    }

    /// POST `/api/vigilancia/ciclo` (`vigilanciaCiclo`).
    pub async fn vigilancia_ciclo(&self) -> Result<ResultadoCiclo> {
        let v = self.vigilancia.lock().unwrap().clone();
        let Some(v) = v else { bail!("Vigilância sem configuração: {}.", self.config_vigilancia().faltando.join(", ")) };
        v.ciclo().await.map_err(|e| anyhow!(e))
    }
}
