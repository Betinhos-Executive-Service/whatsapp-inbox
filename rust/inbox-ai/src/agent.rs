//! Agente de agendamento do botão Claude (porte de `server/agent.ts`): prompts, ferramentas e interpretação das respostas.

use std::sync::LazyLock;

use anyhow::{Result, anyhow};
use inbox_core::types::{Chat, Message};
use regex::Regex;
use serde_json::Value;

use crate::js::{date_time, slice, trim};
use crate::prompts::Prompt;

/// Mensagens recentes que entram no pedido (o agente pode ler mais com `ler_mensagens`).
pub const AGENT_MESSAGES: usize = 60;
pub const AGENT_CHARS: usize = 1500;
/// Consultar cadastros e histórico, criar a reserva e gerar o voucher leva alguns minutos.
pub const AGENT_TIMEOUT_MS: u64 = 900_000;

const DV: &str = "mcp__Dataverse_PROD__";
const WA: &str = "mcp__whatsapp-inbox__";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentStep {
    Analisar,
    Agendar,
}

fn read_tools() -> Vec<String> {
    let mut v: Vec<String> = vec!["Skill".into(), "Read(~/.claude/skills/**)".into()];
    v.extend(["read_query", "search", "describe"].iter().map(|t| format!("{DV}{t}")));
    v.extend(["ler_mensagens", "ler_midia", "perfil_contato"].iter().map(|t| format!("{WA}{t}")));
    v
}

/// Negado mesmo que as permissões globais do Claude Code liberem: alterar, excluir, DEV e terminal.
fn always_denied() -> Vec<String> {
    let mut v: Vec<String> = ["Bash", "PowerShell", "Write", "Edit", "NotebookEdit"].iter().map(|s| s.to_string()).collect();
    v.extend(["update_record", "delete_record", "create_table", "update_table", "delete_table", "invoke_api", "upsert_skill", "delete_skill", "create_skill_resource", "init_file_upload", "commit_file_upload"].iter().map(|t| format!("{DV}{t}")));
    v.push("mcp__Dataverse_DEV".into());
    // `confirmar_acao` executa envios e exclusões preparados: sem ela, o agente (sem humano para confirmar) não envia nada.
    v.extend(
        ["marcar_lida", "atualizar_conversa", "abrir_conversa", "propor_midia", "confirmar_acao", "favoritar_mensagem", "criar_lembrete", "concluir_lembrete", "salvar_contato", "carregar_historico", "resumir_conversa"]
            .iter()
            .map(|t| format!("{WA}{t}")),
    );
    v
}

/// `AGENT_TOOLS[step]`: analisar só lê (e pode propor o pedido dos dados que faltam); agendar cria e propõe o voucher.
pub fn agent_tools(step: AgentStep) -> crate::claude::AgentTools {
    let mut allowed = read_tools();
    let mut disallowed = always_denied();
    match step {
        AgentStep::Analisar => {
            allowed.push(format!("{WA}propor_resposta"));
            disallowed.push(format!("{DV}create_record"));
            disallowed.push(format!("{WA}propor_voucher"));
        }
        AgentStep::Agendar => {
            allowed.push(format!("{DV}create_record"));
            allowed.push(format!("{WA}propor_voucher"));
            disallowed.push(format!("{WA}propor_resposta"));
        }
    }
    crate::claude::AgentTools { allowed, disallowed, timeout_ms: AGENT_TIMEOUT_MS }
}

const ANALYZE: &str = r#"Você é o agente de agendamento do WhatsApp Inbox da Betinhos Executive Service.
A pessoa clicou no botão do Claude nesta conversa para PREPARAR um agendamento. Nesta etapa você só lê: não grave nada no Dataverse. A pessoa vai conferir o seu resumo no app e só então decidir se agenda.

1. Carregue a skill assistente-betinhos (ferramenta Skill) e siga os passos 1 a 5 do fluxo de agendamento (entender o pedido, resolver cadastros, inferir padrões pelo histórico, checar duplicidade, montar o resumo), lendo references/campos.md e references/consultas.md. Ninguém responde perguntas agora.
2. Leia a conversa abaixo. O pedido atual é o das mensagens mais recentes. Áudio e imagem: ler_midia; mais histórico: ler_mensagens.
3. Classifique:
   - "nao_e_agendamento": não é pedido de agendamento (cotação, dúvida, assunto operacional, conversa pessoal).
   - "faltam_dados": falta dado obrigatório ou há ambiguidade (cliente ou passageiro não encontrado ou com mais de um candidato, data ou hora, endereço de saída, destino, dados do voo em saída de Guarulhos, data no passado). Proponha ao cliente, com propor_resposta, uma mensagem curta pedindo só o que falta.
   - "ja_existia": já existe serviço ativo igual (consulta de duplicidade). Liste as OS.
   - "pronto": dá para agendar. Ida e volta ou vários dias: um serviço por trecho.
4. Em "pronto", ponha em "plano" o que a etapa de gravação vai criar: para cada serviço, o payload de create_record de cr40f_reservadeveculos conforme "Payload de criação" de references/campos.md (sem cr40f_id, cr40f_idnovo, campos de passageiro e cr40f_iachaveidempotencia) e os passageiros (GUID de cr40f_bancodedados e nome) na ordem de embarque. Só GUIDs obtidos por consulta.

Responda no fim só com um JSON, sem texto antes ou depois:
{"resultado":"pronto|faltam_dados|ja_existia|nao_e_agendamento","resumo":"1 frase para a pessoa","previa":"resumo do passo 5 da skill para conferir, com *negrito* e marcadores •; vazio se não for pronto","os":["OS-1234"],"plano":{"servicos":[{"reserva":{},"passageiros":[{"id":"<guid>","nome":"Nome"}]}]}}"#;

const SCHEDULE: &str = r#"Você é o agente de agendamento do WhatsApp Inbox da Betinhos Executive Service.
A pessoa conferiu no app o resumo abaixo e clicou em "Agendar". Esse clique é a confirmação explícita do passo 5 da skill assistente-betinhos para criar estes serviços no Dataverse de PRODUÇÃO, com status Solicitado. Crie exatamente o que está no resumo e no plano aprovados: não acrescente nem mude dados. Se algo do plano não bater com o Dataverse (GUID inexistente, serviço igual criado nesse meio-tempo), não grave e explique no resumo.

1. Carregue a skill assistente-betinhos (ferramenta Skill) e siga os passos 6 a 8 do fluxo (criar com chave de idempotência, vincular passageiros, conferir) e TODAS as regras invioláveis, lendo references/campos.md, references/consultas.md e references/voucher.md.
2. Antes de criar, refaça a checagem de duplicidade. Se a ação aprovada for só gerar o voucher de OS existentes, não crie nada.
3. Depois, releia as OS no Dataverse e chame propor_voucher com os dados lidos (nunca suposições; campo vazio fica vazio). Na legenda, a mensagem de confirmação ao cliente no formato "Texto de confirmação (WhatsApp)" de references/voucher.md. OS sem número OS-xxxx válido não vai para o voucher: explique no resumo.
4. Nunca envie mensagem ao cliente: propor_voucher só cria um rascunho que a pessoa revisa e envia.

Responda no fim só com um JSON, sem texto antes ou depois:
{"resultado":"agendado|ja_existia|erro","os":["OS-1234"],"resumo":"até 2 frases para a pessoa: o que foi feito e o que conferir"}"#;

fn line(m: &Message, chat: &Chat) -> String {
    let author = if m.from_me {
        "Betinhos".to_string()
    } else {
        match (&m.sender, chat.is_group) {
            (Some(s), true) if !s.is_empty() => s.split('@').next().unwrap_or("").to_string(),
            _ => chat.name.clone(),
        }
    };
    let media = match &m.media {
        Some(md) if !md.is_null() => {
            let ty = md.get("type").and_then(Value::as_str).unwrap_or("undefined");
            match md.get("fileName").and_then(Value::as_str).filter(|f| !f.is_empty()) {
                Some(f) => format!(" {{{ty} {f}}}"),
                None => format!(" {{{ty}}}"),
            }
        }
        _ => String::new(),
    };
    let text = if m.deleted { "(apagada)".to_string() } else { slice(&m.text, AGENT_CHARS) };
    format!("[{}] {author}: {text}{media}  #{}", date_time(m.at), m.id)
}

fn header(chat: &Chat, now_ms: i64) -> String {
    let phone = chat.phone.as_deref().filter(|p| !p.is_empty()).map(|p| format!(" (+{p})")).unwrap_or_default();
    format!("Conversa: {}{phone}{}\njid (use nas ferramentas do WhatsApp Inbox): {}\nAgora: {} (America/Sao_Paulo)", chat.name, if chat.is_group { " · grupo" } else { "" }, chat.jid, date_time(now_ms))
}

/// A conversa vai pela entrada padrão (nunca pela linha de comando).
pub fn analyze_prompt(chat: &Chat, messages: &[Message], now_ms: i64) -> Prompt {
    let filtered: Vec<&Message> = messages.iter().filter(|m| m.kind != "system").collect();
    let recent = &filtered[filtered.len().saturating_sub(AGENT_MESSAGES)..];
    Prompt {
        system: ANALYZE.into(),
        user: format!("{}\n\nMensagens recentes, mais antigas primeiro (\"Betinhos\" = nós):\n{}", header(chat, now_ms), recent.iter().map(|m| line(m, chat)).collect::<Vec<_>>().join("\n")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnalysisResult {
    Pronto,
    FaltamDados,
    JaExistia,
    NaoEAgendamento,
}

impl AnalysisResult {
    pub fn as_str(self) -> &'static str {
        match self {
            AnalysisResult::Pronto => "pronto",
            AnalysisResult::FaltamDados => "faltam_dados",
            AnalysisResult::JaExistia => "ja_existia",
            AnalysisResult::NaoEAgendamento => "nao_e_agendamento",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Analysis {
    pub resultado: AnalysisResult,
    pub resumo: String,
    pub previa: String,
    pub os: Vec<String>,
    pub plano: Option<Value>,
}

pub fn schedule_prompt(chat: &Chat, analysis: &Analysis, now_ms: i64) -> Prompt {
    let action = if analysis.resultado == AnalysisResult::JaExistia {
        format!("Ação aprovada: só gerar o voucher das OS existentes ({}). Não crie nada.", analysis.os.join(", "))
    } else {
        "Ação aprovada: agendar os serviços do plano.".to_string()
    };
    let previa = if analysis.previa.is_empty() { &analysis.resumo } else { &analysis.previa };
    let plano = crate::js::normalize_numbers(analysis.plano.clone().unwrap_or(Value::Null));
    Prompt {
        system: SCHEDULE.into(),
        user: format!("{}\n\n{action}\n\nResumo aprovado pela pessoa:\n{previa}\n\nPlano aprovado (JSON):\n{}", header(chat, now_ms), plano),
    }
}

fn text_field(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn os_list(v: &Value) -> Vec<String> {
    match v.get("os").and_then(Value::as_array) {
        Some(a) if a.iter().all(Value::is_string) => a.iter().take(20).filter_map(|x| x.as_str().map(String::from)).collect(),
        _ => Vec::new(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleResult {
    Agendado,
    JaExistia,
    Erro,
}

impl ScheduleResult {
    pub fn as_str(self) -> &'static str {
        match self {
            ScheduleResult::Agendado => "agendado",
            ScheduleResult::JaExistia => "ja_existia",
            ScheduleResult::Erro => "erro",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scheduled {
    pub resultado: ScheduleResult,
    pub resumo: String,
    pub os: Vec<String>,
}

static FENCED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)```(?:json)?\s*(.*?)```").unwrap());

/// JSON da resposta: inteiro, dentro de bloco ```json ou do primeiro { ao último }.
pub fn extract_json(raw: &str) -> Option<Value> {
    let fenced = FENCED.captures(raw).and_then(|c| c.get(1)).map(|m| m.as_str().to_string());
    let braces = match (raw.find('{'), raw.rfind('}')) {
        (Some(a), Some(b)) if b >= a => Some(raw[a..=b].to_string()),
        _ => None,
    };
    for candidate in [Some(trim(raw).to_string()), fenced, braces].into_iter().flatten() {
        if candidate.is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(&candidate) {
            return Some(v);
        }
    }
    None
}

fn outside_format(raw: &str) -> anyhow::Error {
    anyhow!("O Claude respondeu fora do formato esperado: {}", slice(trim(raw), 300))
}

/// `parseOutcome(analysisSchema, raw)`.
pub fn parse_analysis(raw: &str) -> Result<Analysis> {
    let v = extract_json(raw).ok_or_else(|| outside_format(raw))?;
    let resultado = match v.get("resultado").and_then(Value::as_str) {
        Some("pronto") => AnalysisResult::Pronto,
        Some("faltam_dados") => AnalysisResult::FaltamDados,
        Some("ja_existia") => AnalysisResult::JaExistia,
        Some("nao_e_agendamento") => AnalysisResult::NaoEAgendamento,
        _ => return Err(outside_format(raw)),
    };
    Ok(Analysis { resultado, resumo: text_field(&v, "resumo"), previa: text_field(&v, "previa"), os: os_list(&v), plano: v.get("plano").cloned() })
}

/// `parseOutcome(scheduleSchema, raw)`.
pub fn parse_scheduled(raw: &str) -> Result<Scheduled> {
    let v = extract_json(raw).ok_or_else(|| outside_format(raw))?;
    let resultado = match v.get("resultado").and_then(Value::as_str) {
        Some("agendado") => ScheduleResult::Agendado,
        Some("ja_existia") => ScheduleResult::JaExistia,
        Some("erro") => ScheduleResult::Erro,
        _ => return Err(outside_format(raw)),
    };
    Ok(Scheduled { resultado, resumo: text_field(&v, "resumo"), os: os_list(&v) })
}

#[cfg(test)]
mod agent_tools_tests {
    use super::*;

    #[test]
    fn agente_nunca_confirma_envio() {
        for step in [AgentStep::Analisar, AgentStep::Agendar] {
            let tools = agent_tools(step);
            assert!(tools.disallowed.contains(&format!("{WA}confirmar_acao")));
            assert!(!tools.allowed.iter().any(|t| tools.disallowed.contains(t)));
        }
    }
}
