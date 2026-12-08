//! IA pelo Claude (porte de `server/claude.ts`): plano (`claude -p` neste PC) ou API da Anthropic com chave.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use async_trait::async_trait;
use inbox_core::types::Message;
use reqwest::Client;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::http::{self, Retry, Transport};
use crate::js::{slice, trim};
use crate::pricing::TokenUsage;
use crate::prompts::{self, AudioSummary, Persona, Prompt, Summary};

/// Aliases do plano: (alias, nome, dica).
pub const CLAUDE_MODELS: [(&str, &str, &str); 4] = [
    ("sonnet", "Sonnet", "Equilíbrio entre qualidade e limite do plano."),
    ("opus", "Opus", "Mais forte e mais lento. Gasta mais do limite do plano."),
    ("fable", "Fable", "O mais capaz. Mais lento e gasta mais do limite do plano."),
    ("haiku", "Haiku", "Mais rápido. Gasta menos do limite do plano."),
];
pub fn is_claude_model(v: &str) -> bool {
    CLAUDE_MODELS.iter().any(|m| m.0 == v)
}
pub const DEFAULT_CLAUDE_MODEL: &str = "sonnet";

pub const CLAUDE_EFFORTS: [&str; 6] = ["default", "low", "medium", "high", "xhigh", "max"];

/// ID da API da Anthropic para cada alias do plano.
pub fn claude_api_id(model: &str) -> &'static str {
    match model {
        "opus" => "claude-opus-5-5",
        "fable" => "claude-fable-5-1",
        "haiku" => "claude-haiku-5-5",
        _ => "claude-sonnet-5-5",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Plan,
    Api,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudeOptions {
    pub backend: Backend,
    pub effort: String,
    pub context_messages: i64,
    pub message_chars: i64,
}

impl Default for ClaudeOptions {
    fn default() -> Self {
        Self { backend: Backend::Plan, effort: "default".into(), context_messages: 120, message_chars: 1500 }
    }
}

fn int_in(v: Option<&Value>, min: f64, max: f64, default: i64) -> i64 {
    match v.and_then(Value::as_f64) {
        Some(n) if n.is_finite() && n.fract() == 0.0 && n >= min && n <= max => n as i64,
        _ => default,
    }
}

impl ClaudeOptions {
    /// `parseClaudeOptions`.
    pub fn parse(raw: Option<&str>) -> Self {
        let d = Self::default();
        let Some(raw) = raw.filter(|r| !r.is_empty()) else { return d };
        let Ok(v) = serde_json::from_str::<Value>(raw) else { return d };
        if !v.is_object() {
            return d;
        }
        Self {
            backend: if v.get("backend").and_then(Value::as_str) == Some("api") { Backend::Api } else { Backend::Plan },
            effort: v.get("effort").and_then(Value::as_str).filter(|e| CLAUDE_EFFORTS.contains(e)).unwrap_or("default").into(),
            context_messages: int_in(v.get("contextMessages"), 10.0, 1000.0, d.context_messages),
            message_chars: int_in(v.get("messageChars"), 100.0, 10000.0, d.message_chars),
        }
    }
    /// JSON do estado de IA (mesma ordem de chaves do zod).
    pub fn to_json(&self) -> Value {
        json!({
            "backend": if self.backend == Backend::Api { "api" } else { "plan" }, "effort": self.effort,
            "contextMessages": self.context_messages, "messageChars": self.message_chars,
        })
    }
    pub fn window(&self) -> prompts::Window {
        prompts::Window { messages: self.context_messages as usize, chars: self.message_chars as usize }
    }
}

/// Só leitura no Dataverse de PROD; qualquer outra ferramenta é negada no modo não interativo.
pub const CLAUDE_ALLOWED_TOOLS: [&str; 3] = ["mcp__Dataverse_PROD__read_query", "mcp__Dataverse_PROD__search", "mcp__Dataverse_PROD__describe"];
const TIMEOUT_MS: u64 = 180_000;
fn effort_timeout(effort: &str) -> u64 {
    match effort {
        "high" => 300_000,
        "xhigh" => 420_000,
        "max" => 600_000,
        _ => TIMEOUT_MS,
    }
}
const DATAVERSE_HINT: &str = "\n\nSe precisar confirmar dados de reservas, motoristas ou passageiros, consulte o Dataverse só para leitura. Responda apenas com o texto pedido, sem comentar as consultas.";

/// Caminho do executável: `CLAUDE_BIN`, a instalação nativa (~/.local/bin) ou o PATH.
pub fn find_claude_bin() -> Option<PathBuf> {
    if let Some(bin) = std::env::var_os("CLAUDE_BIN").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(bin);
        return p.exists().then_some(p);
    }
    let name = if cfg!(windows) { "claude.exe" } else { "claude" };
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        dirs.push(PathBuf::from(home).join(".local").join("bin"));
    }
    if let Some(path) = std::env::var_os("PATH").or_else(|| std::env::var_os("Path")) {
        dirs.extend(std::env::split_paths(&path).filter(|p| !p.as_os_str().is_empty()));
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.exists())
}

/// Executa o CLI; separado para os testes trocarem por um falso.
#[async_trait]
pub trait ClaudeRun: Send + Sync {
    async fn run(&self, bin: &Path, args: &[String], input: &str, cwd: &Path, timeout_ms: u64) -> Result<String>;
}

/// Execução real: sem shell, sem janela; o texto vai pela entrada padrão.
pub struct ProcessRunner;

#[async_trait]
impl ClaudeRun for ProcessRunner {
    async fn run(&self, bin: &Path, args: &[String], input: &str, cwd: &Path, timeout_ms: u64) -> Result<String> {
        let mut cmd = tokio::process::Command::new(bin);
        cmd.args(args).current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let mut child = cmd.spawn().map_err(|e| anyhow!("Não foi possível abrir o Claude Code ({}).", os_message(&e)))?;
        let mut stdin = child.stdin.take();
        let mut stdout = child.stdout.take().ok_or_else(|| anyhow!("sem stdout"))?;
        let mut stderr = child.stderr.take().ok_or_else(|| anyhow!("sem stderr"))?;
        let input = input.as_bytes().to_vec();
        let work = async {
            let write = async {
                if let Some(mut s) = stdin.take() {
                    let _ = s.write_all(&input).await;
                    let _ = s.shutdown().await;
                }
            };
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let read_out = stdout.read_to_end(&mut out);
            let read_err = stderr.read_to_end(&mut err);
            let (_, _, _) = tokio::join!(write, read_out, read_err);
            let status = child.wait().await;
            (String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).into_owned(), status)
        };
        match tokio::time::timeout(Duration::from_millis(timeout_ms), work).await {
            Err(_) => bail!("O Claude demorou demais para responder. Tente de novo."),
            Ok((out, err, status)) => {
                if !trim(&out).is_empty() {
                    return Ok(out);
                }
                let code = status.ok().and_then(|s| s.code()).map(|c| c.to_string()).unwrap_or_else(|| "null".into());
                Err(anyhow!("{}", format!("O Claude Code saiu sem resposta (código {code}). {}", slice(trim(&err), 200)).trim()))
            }
        }
    }
}

fn os_message(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "spawn ENOENT".into(),
        _ => e.to_string(),
    }
}

/// Escolhas de modelo, opções e chave lidas das configurações a cada chamada.
#[derive(Clone, Debug)]
pub struct ClaudeCfg {
    /// Alias do plano (`sonnet`, `opus`, `fable`, `haiku`).
    pub model: String,
    pub options: ClaudeOptions,
    pub api_key: Option<String>,
}

/// Ferramentas próprias do agente: `disallowed` vence permissões globais do Claude Code.
#[derive(Clone, Debug)]
pub struct AgentTools {
    pub allowed: Vec<String>,
    pub disallowed: Vec<String>,
    pub timeout_ms: u64,
}

#[derive(Clone)]
pub struct Claude {
    client: Client,
    cwd: PathBuf,
    runner: Arc<dyn ClaudeRun>,
    bin: Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>,
    /// Só para testes; padrão `ANTHROPIC_BASE_URL` ou a API oficial.
    pub api_base: Option<String>,
    pub retry: Retry,
}

impl Claude {
    pub fn new(client: Client, cwd: impl Into<PathBuf>) -> Self {
        Self { client, cwd: cwd.into(), runner: Arc::new(ProcessRunner), bin: Arc::new(find_claude_bin), api_base: None, retry: Retry::anthropic(2) }
    }
    /// Há `claude` instalado neste PC (o `!!findClaudeBin()` do estado de IA).
    pub fn has_bin(&self) -> bool {
        (self.bin)().is_some()
    }

    /// Caminho do `claude`, se houver.
    pub fn bin_path(&self) -> Option<PathBuf> {
        (self.bin)()
    }

    /// Corpo enviado à API de mensagens (separado para o teste de paridade).
    pub fn api_body(cfg: &ClaudeCfg, prompt: &Prompt) -> Value {
        let mut o = Map::new();
        o.insert("model".into(), json!(claude_api_id(&cfg.model)));
        o.insert("max_tokens".into(), json!(16000));
        o.insert("cache_control".into(), json!({ "type": "ephemeral" }));
        o.insert("system".into(), json!(prompt.system));
        o.insert("messages".into(), json!([{ "role": "user", "content": prompt.user }]));
        if cfg.options.effort != "default" {
            o.insert("output_config".into(), json!({ "effort": cfg.options.effort }));
        }
        if cfg.model != "haiku" {
            o.insert("fallbacks".into(), json!("default"));
        }
        Value::Object(o)
    }

    /// Argumentos do `claude -p` (separado para o teste de paridade).
    pub fn plan_args(cfg: &ClaudeCfg, system: &str, tools: Option<&AgentTools>) -> Vec<String> {
        let hint = if tools.is_some() { "" } else { DATAVERSE_HINT };
        let allowed = match tools {
            Some(t) => t.allowed.join(","),
            None => CLAUDE_ALLOWED_TOOLS.join(","),
        };
        // Lista vazia (tradução): nenhum MCP carregado, o que também deixa a chamada mais rápida.
        let allowed_args = if allowed.is_empty() { vec!["--strict-mcp-config".to_string()] } else { vec!["--allowedTools".to_string(), allowed] };
        let mut args: Vec<String> = ["-p", "--output-format", "json", "--model"].iter().map(|s| s.to_string()).collect();
        args.push(cfg.model.clone());
        args.push("--append-system-prompt".into());
        args.push(format!("{system}{hint}"));
        args.extend(allowed_args);
        if let Some(t) = tools.filter(|t| !t.disallowed.is_empty()) {
            args.push("--disallowedTools".into());
            args.push(t.disallowed.join(","));
        }
        if cfg.options.effort != "default" {
            args.push("--effort".into());
            args.push(cfg.options.effort.clone());
        }
        args
    }

    /// Execução com ferramentas próprias (agente de agendamento).
    pub async fn agent(&self, cfg: &ClaudeCfg, prompt: &Prompt, tools: &AgentTools) -> Result<(String, TokenUsage)> {
        self.complete_plan(cfg, prompt, Some(tools)).await
    }

    pub async fn complete(&self, cfg: &ClaudeCfg, prompt: &Prompt) -> Result<(String, TokenUsage)> {
        if cfg.options.backend == Backend::Api { self.complete_api(cfg, prompt).await } else { self.complete_plan(cfg, prompt, None).await }
    }

    async fn complete_api(&self, cfg: &ClaudeCfg, prompt: &Prompt) -> Result<(String, TokenUsage)> {
        let Some(key) = cfg.api_key.as_deref().filter(|k| !k.is_empty()) else { bail!("Chave da API da Anthropic não configurada. Confira em Configurações › IA.") };
        let base = self.api_base.clone().or_else(|| std::env::var("ANTHROPIC_BASE_URL").ok().filter(|v| !v.is_empty())).unwrap_or_else(|| "https://api.anthropic.com".into());
        let url = format!("{}/v1/messages?beta=true", base.trim_end_matches('/'));
        let body = Self::api_body(cfg, prompt).to_string();
        let with_beta = cfg.model != "haiku";
        let reply = http::send(
            || {
                let mut r = self.client.post(&url).header("x-api-key", key).header("anthropic-version", "2023-06-01").header("content-type", "application/json").header("accept", "application/json");
                if with_beta {
                    r = r.header("anthropic-beta", "server-side-fallback-2026-07-01");
                }
                r.body(body.clone())
            },
            Duration::from_millis(effort_timeout(&cfg.options.effort)),
            self.retry,
        )
        .await
        .map_err(|t| {
            let m = match t {
                Transport::Timeout => "Request timed out.",
                Transport::Connection => "Connection error.",
            };
            anyhow!("A API da Anthropic recusou o pedido (sem status: {m}).")
        })?;
        if !reply.ok() {
            match reply.status {
                401 => bail!("Chave da API da Anthropic inválida. Confira em Configurações › IA."),
                429 => bail!("Limite da API da Anthropic atingido. Tente de novo em instantes."),
                s => bail!("A API da Anthropic recusou o pedido ({s}: {}).", slice(&http::anthropic_error(s, &reply.body), 200)),
            }
        }
        let res: Value = serde_json::from_str(&reply.body).unwrap_or(Value::Null);
        if res.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
            bail!("O Claude recusou responder a este pedido.");
        }
        let text: String = res.get("content").and_then(Value::as_array).map(|c| c.iter().map(|b| if b.get("type").and_then(Value::as_str) == Some("text") { b.get("text").and_then(Value::as_str).unwrap_or("") } else { "" }).collect()).unwrap_or_default();
        let text = trim(&text).to_string();
        if text.is_empty() {
            bail!("O Claude não respondeu.");
        }
        let n = |k: &str| res.pointer(&format!("/usage/{k}")).and_then(Value::as_f64).unwrap_or(0.0) as i64;
        let cached = n("cache_read_input_tokens") + n("cache_creation_input_tokens");
        Ok((text, TokenUsage { input_tokens: n("input_tokens") + cached, output_tokens: n("output_tokens"), cached_tokens: n("cache_read_input_tokens") }))
    }

    async fn complete_plan(&self, cfg: &ClaudeCfg, prompt: &Prompt, tools: Option<&AgentTools>) -> Result<(String, TokenUsage)> {
        let Some(bin) = (self.bin)() else { bail!("Claude Code não encontrado neste PC. Instale e faça login com `claude` no terminal.") };
        let _ = std::fs::create_dir_all(&self.cwd);
        let args = Self::plan_args(cfg, &prompt.system, tools);
        let timeout = effort_timeout(&cfg.options.effort).max(tools.map(|t| t.timeout_ms).unwrap_or(0));
        let raw = self.runner.run(&bin, &args, &prompt.user, &self.cwd, timeout).await?;
        let unreadable = || anyhow!("O Claude Code devolveu uma resposta ilegível. Confira se o login está ativo (`claude` no terminal).");
        let (Some(a), Some(b)) = (raw.find('{'), raw.rfind('}')) else { return Err(unreadable()) };
        if b < a {
            return Err(unreadable());
        }
        let data: Value = serde_json::from_str(&raw[a..=b]).map_err(|_| unreadable())?;
        let text = data.get("result").and_then(Value::as_str).map(|t| trim(t).to_string()).filter(|t| !t.is_empty());
        let is_error = data.get("is_error").is_some_and(|v| !matches!(v, Value::Null | Value::Bool(false)));
        let Some(text) = text.filter(|_| !is_error) else {
            let t = data.get("result").and_then(Value::as_str).map(trim).unwrap_or("");
            if t.is_empty() { bail!("O Claude não respondeu.") } else { bail!("O Claude não respondeu: {}", slice(t, 200)) }
        };
        let n = |k: &str| data.pointer(&format!("/usage/{k}")).and_then(Value::as_f64).unwrap_or(0.0) as i64;
        let cached = n("cache_read_input_tokens") + n("cache_creation_input_tokens");
        Ok((text, TokenUsage { input_tokens: n("input_tokens") + cached, output_tokens: n("output_tokens"), cached_tokens: cached }))
    }

    /// Tradução (JSON `{from,text}`, lido por `translate::parse_translation`). Texto do contato é entrada não
    /// confiável: sem ferramentas (nem Dataverse) e sem o `DATAVERSE_HINT`.
    pub async fn translate(&self, cfg: &ClaudeCfg, prompt: &Prompt) -> Result<(String, TokenUsage)> {
        if cfg.options.backend == Backend::Api {
            return self.complete_api(cfg, prompt).await;
        }
        let mut disallowed = vec!["mcp__Dataverse_PROD".to_string()];
        disallowed.extend(CLAUDE_ALLOWED_TOOLS.iter().map(|t| t.to_string()));
        // Texto do contato é entrada não confiável: nem leitura de arquivos (Read/Glob/Grep) nem subagente.
        disallowed.extend(["Bash", "Edit", "Write", "WebFetch", "WebSearch", "Read", "Glob", "Grep", "Task", "NotebookEdit"].map(String::from));
        self.complete_plan(cfg, prompt, Some(&AgentTools { allowed: vec![], disallowed, timeout_ms: 0 })).await
    }

    pub async fn draft(&self, cfg: &ClaudeCfg, contact: &str, messages: &[Message], instructions: &str, own: &str) -> Result<(String, TokenUsage)> {
        let window = cfg.options.window();
        if !trim(own).is_empty() {
            let (text, usage) = self.complete(cfg, &prompts::polish_prompt(contact, messages, own, window)).await?;
            return Ok((prompts::unquote(&text), usage));
        }
        let (text, usage) = self.complete(cfg, &prompts::draft_prompt(contact, messages, instructions, true, window)).await?;
        Ok((prompts::guard_draft(&prompts::unquote(&text), &prompts::plain_transcript(contact, messages, window)), usage))
    }

    pub async fn summarize(&self, cfg: &ClaudeCfg, contact: &str, messages: &[Message]) -> Result<(Summary, TokenUsage)> {
        let (text, usage) = self.complete(cfg, &prompts::summary_prompt(contact, messages, true, cfg.options.window())).await?;
        Ok((prompts::parse_summary(&text), usage))
    }

    pub async fn summarize_audio(&self, cfg: &ClaudeCfg, contact: &str, transcript: &str) -> Result<(AudioSummary, TokenUsage)> {
        let (text, usage) = self.complete(cfg, &prompts::audio_summary_prompt(contact, transcript)).await?;
        Ok((prompts::parse_audio_summary(&text).map_err(|e| anyhow!(e))?, usage))
    }

    pub async fn persona(&self, cfg: &ClaudeCfg, contact: &str, messages: &[Message]) -> Result<(Persona, TokenUsage)> {
        let (text, usage) = self.complete(cfg, &prompts::persona_prompt(contact, messages, prompts::PERSONA_WINDOW)).await?;
        Ok((prompts::parse_persona(&text).map_err(|e| anyhow!(e))?, usage))
    }
}
