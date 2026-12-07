//! Prompts e proteções comuns aos provedores de IA (porte de `server/ai.ts`).

use std::sync::LazyLock;

use inbox_core::types::Message;
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use crate::js::{self, collapse_ws, slice, trim};
use crate::jev::{PRIORITIES, Priority};

pub const DEFAULT_INSTRUCTIONS: &str = "Você responde pela Betinhos Executive Service, transporte executivo terrestre. Tom humano, preciso e seguro: cordial, direto, sem gírias e sem exagero. Frases curtas. Nunca invente preço, horário, placa ou nome de motorista: se faltar a informação, diga que vai confirmar.";

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub resumo: String,
    pub pedido: String,
    pub proximo_passo: String,
}

/// Janela de conversa enviada ao modelo: quantas mensagens recentes e quantos caracteres por mensagem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub messages: usize,
    pub chars: usize,
}

/// Janela padrão; cada provedor passa a sua.
pub const DEFAULT_WINDOW: Window = Window { messages: 40, chars: 600 };
/// Janela maior que a do rascunho: o perfil olha o histórico, não só o assunto atual.
pub const PERSONA_WINDOW: Window = Window { messages: 400, chars: 300 };

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub system: String,
    pub user: String,
}

fn last_from_contact(messages: &[Message]) -> String {
    messages.iter().rev().find(|m| !m.from_me && !trim(&m.text).is_empty()).map(|m| slice(&m.text, 400)).unwrap_or_default()
}

fn transcript(contact: &str, messages: &[Message], with_time: bool, window: Window) -> String {
    let with_text: Vec<&Message> = messages.iter().filter(|m| !trim(&m.text).is_empty()).collect();
    // `slice(-0)` do JavaScript devolve tudo.
    let from = if window.messages == 0 { 0 } else { with_text.len().saturating_sub(window.messages) };
    with_text[from..]
        .iter()
        .map(|m| {
            let when = if with_time { format!("[{}] ", js::day_month_time(m.at)) } else { String::new() };
            format!("{when}{}: {}", if m.from_me { "Eu" } else { contact }, slice(&m.text, window.chars))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

const DRAFT_RULES: &str = "Escreva em português do Brasil. Responda só com o texto da mensagem, sem aspas, sem explicações e sem assinatura.\nUse apenas informações que estão na conversa. Se pedirem preço, valor, horário, placa ou motorista e isso não estiver na conversa, diga que vai confirmar e retornar. Não escreva números que não estejam na conversa.\nAcompanhe o tom da conversa: com amigos e família, informal e curto; com clientes, cordial e profissional.";

/// Revisão do texto que eu já escrevi: corrige e deixa minimamente formal, sem mudar o sentido.
pub fn polish_prompt(contact: &str, messages: &[Message], own: &str, window: Window) -> Prompt {
    Prompt {
        system: "Você revisa mensagens de WhatsApp da Betinhos Executive Service, transporte executivo terrestre. Escreva em português do Brasil. Responda só com o texto revisado, sem aspas, sem explicações e sem assinatura.\nCorrija ortografia, acentuação, pontuação e concordância. Deixe o tom minimamente formal e corporativo: cordial, claro e direto, sem gírias nem exagero.\nPreserve o sentido, os fatos, os números, os nomes e a formatação do WhatsApp (*negrito*, _itálico_, quebras de linha). Não acrescente informações nem responda à conversa.".to_string(),
        user: format!("Conversa de WhatsApp com {contact} (só como contexto):\n{}\n\nTexto que vou enviar, para revisar:\n{own}", transcript(contact, messages, false, window)),
    }
}

/// Pedido de rascunho. `with_time`: data/hora em cada mensagem (o modelo da nuvem usa bem; o local se confunde).
pub fn draft_prompt(contact: &str, messages: &[Message], instructions: &str, with_time: bool, window: Window) -> Prompt {
    let instructions = if instructions.is_empty() { DEFAULT_INSTRUCTIONS } else { instructions };
    let hint = if with_time { " (mais antigas primeiro; as últimas são as que importam)" } else { "" };
    Prompt {
        system: format!("{instructions}\n{DRAFT_RULES}"),
        user: format!(
            "Conversa de WhatsApp com {contact}{hint}:\n{}\n\nÚltima mensagem de {contact}: \"{}\"\n\nEscreva a minha próxima resposta, respondendo diretamente a essa última mensagem. Não repita o que eu já escrevi antes.",
            transcript(contact, messages, with_time, window),
            last_from_contact(messages)
        ),
    }
}

pub fn summary_prompt(contact: &str, messages: &[Message], with_time: bool, window: Window) -> Prompt {
    let hint = if with_time { " (mais antigas primeiro)" } else { "" };
    Prompt {
        system: "Você resume conversas de atendimento em português do Brasil, de forma objetiva. Use exatamente o formato pedido, com frases curtas e sem inventar fatos. O assunto atual é o das mensagens mais recentes; assuntos antigos já encerrados não entram no pedido nem no próximo passo.".to_string(),
        user: format!(
            "Conversa de WhatsApp com {contact}{hint}:\n{}\n\nÚltima mensagem de {contact}: \"{}\"\n\nResponda exatamente neste formato:\nRESUMO: <até 2 frases sobre o assunto atual da conversa>\nPEDIDO: <o que {contact} está pedindo ou perguntando e ainda não foi respondido; se nada estiver pendente, escreva \"nada pendente\">\nPRÓXIMO PASSO: <a ação que eu devo fazer agora, ou \"nenhuma ação necessária\">",
            transcript(contact, messages, with_time, window),
            last_from_contact(messages)
        ),
    }
}

/// Tira as aspas que o modelo às vezes põe em volta do rascunho.
pub fn unquote(text: &str) -> String {
    let mut s = text;
    if let Some(r) = s.strip_prefix(['"', '“']) {
        s = r;
    }
    if let Some(r) = s.strip_suffix(['"', '”']) {
        s = r;
    }
    trim(s).to_string()
}

/// Conversa sem horários, para a trava do rascunho (horário de envio não conta como dado citado).
pub fn plain_transcript(contact: &str, messages: &[Message], window: Window) -> String {
    transcript(contact, messages, false, window)
}

static PRICE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(R\$\s*[0-9][0-9.,]*|(?-u:\b)[0-9][0-9.]*,[0-9]{2}(?-u:\b)|(?-u:\b)[0-9]+\s*(reais|mil)(?-u:\b))").unwrap());
static TIME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?-u:\b)([01]?[0-9]|2[0-3])(h|:)[0-5]?[0-9]?(?-u:\b)").unwrap());
static PLATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u:\b)[A-Z]{3}-?[0-9][A-Z0-9][0-9]{2}(?-u:\b)").unwrap());
/// Pedido de dado sensível: o app nunca sugere pedir isso por WhatsApp.
static SENSITIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?-u:\b)(cart[aã]o|cvv|c[oó]digo de seguran[cç]a|senha|cpf|rg|dados banc[aá]rios|n[uú]mero da conta)(?-u:\b)").unwrap()
});
static DIACRITIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Diacritic}").unwrap());

/// Sem acentos, em minúsculas e sem espaços (`fold` do ai.ts).
pub fn fold(t: &str) -> String {
    let nfd: String = t.nfd().collect();
    let no_marks = DIACRITIC.replace_all(&nfd, "").to_lowercase();
    no_marks.chars().filter(|c| !js::is_js_space(*c)).collect()
}

/// `draft.split(/(?<=[.!?])\s+/)`.
fn split_sentences(draft: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut prev: Option<char> = None;
    let mut iter = draft.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if js::is_js_space(c) && matches!(prev, Some('.' | '!' | '?')) {
            let mut end = i + c.len_utf8();
            while let Some(&(j, d)) = iter.peek() {
                if !js::is_js_space(d) {
                    break;
                }
                end = j + d.len_utf8();
                iter.next();
            }
            out.push(&draft[start..i]);
            start = end;
            prev = Some(' ');
            continue;
        }
        prev = Some(c);
    }
    out.push(&draft[start..]);
    out
}

/// Modelo pequeno às vezes inventa preço, horário ou placa. Toda frase do rascunho com um desses
/// dados que NÃO aparece na conversa sai, e entra um "vou confirmar".
pub fn guard_draft(draft: &str, conversation: &str) -> String {
    let known = fold(conversation);
    let (mut removed_price, mut removed_other, mut removed_sensitive) = (false, false, false);
    let conversation_sensitive = SENSITIVE.is_match(conversation);
    let kept: Vec<&str> = split_sentences(draft)
        .into_iter()
        .filter(|sentence| {
            if SENSITIVE.is_match(sentence) && !conversation_sensitive {
                removed_sensitive = true;
                return false;
            }
            for (re, is_price) in [(&*PRICE, true), (&*TIME, false), (&*PLATE, false)] {
                if let Some(m) = re.find(sentence)
                    && !known.contains(&fold(m.as_str()))
                {
                    if is_price {
                        removed_price = true;
                    } else {
                        removed_other = true;
                    }
                    return false;
                }
            }
            true
        })
        .collect();
    let mut out = trim(&kept.join(" ")).to_string();
    if removed_sensitive && out.is_empty() {
        out = "Vou verificar e já te retorno.".to_string();
    }
    if removed_price {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str("Vou confirmar o valor e já te retorno.");
    } else if removed_other {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str("Vou confirmar os detalhes e já te retorno.");
    }
    out
}

/// O rascunho é (quase) igual a algo que eu já mandei nesta conversa?
pub fn repeats_mine(draft: &str, mine: &[String]) -> bool {
    let d = fold(draft);
    if d.is_empty() {
        return true;
    }
    mine.iter().any(|m| {
        let t = fold(m);
        t.encode_utf16().count() > 10 && (d == t || d.contains(&t) || t.contains(&d))
    })
}

static RESUMO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)RESUMO\s*:\s*").unwrap());
static PEDIDO_START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)PEDIDO\s*:\s*").unwrap());
static PEDIDO_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s*PEDIDO\s*:").unwrap());
static PROXIMO_START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)PR[ÓO]XIMO\s+PASSO\s*:\s*").unwrap());
static PROXIMO_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s*PR[ÓO]XIMO\s+PASSO\s*:").unwrap());

/// `raw.match(/LABEL\s*:\s*([\s\S]*?)(?=\s*END\s*:|$)/i)`: o texto entre o rótulo e o próximo rótulo (ou o fim), aparado.
fn grab(raw: &str, start: &Regex, end: Option<&Regex>) -> String {
    let Some(m) = start.find(raw) else { return String::new() };
    let rest = &raw[m.end()..];
    let body = match end.and_then(|e| e.find(rest)) {
        Some(e) => &rest[..e.start()],
        None => rest,
    };
    collapse_ws(trim(body))
}

/// Lê o formato "RESUMO: / PEDIDO: / PRÓXIMO PASSO:" com tolerância a variações do modelo.
pub fn parse_summary(raw: &str) -> Summary {
    // Os rótulos podem vir na mesma linha: o modelo pequeno às vezes não quebra linha.
    let resumo = grab(raw, &RESUMO, Some(&PEDIDO_END));
    let pedido = grab(raw, &PEDIDO_START, Some(&PROXIMO_END));
    let proximo_passo = grab(raw, &PROXIMO_START, None);
    Summary { resumo: if resumo.is_empty() { slice(trim(raw), 400) } else { resumo }, pedido, proximo_passo }
}

/// Perfil de uma pessoa a partir do histórico: o que notar antes de falar com ela.
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct Persona {
    pub resumo: String,
    pub trabalho: Vec<String>,
    pub comportamento: Vec<String>,
    pub personalidade: Vec<String>,
    pub pagamento: Vec<String>,
    pub atencao: Vec<String>,
}

/// Persona gravada em disco: perfil + quando foi gerado e quantas mensagens entraram.
#[derive(Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct PersonaRecord {
    pub resumo: String,
    pub trabalho: Vec<String>,
    pub comportamento: Vec<String>,
    pub personalidade: Vec<String>,
    pub pagamento: Vec<String>,
    pub atencao: Vec<String>,
    pub at: i64,
    pub messages: usize,
}

pub fn persona_prompt(contact: &str, messages: &[Message], window: Window) -> Prompt {
    Prompt {
        system: "Você analisa o histórico de WhatsApp da Betinhos Executive Service (transporte executivo terrestre) com um contato e monta um perfil prático para quem vai atendê-lo. Escreva em português do Brasil, frases curtas e objetivas. Baseie-se só no que está nas mensagens: não invente fatos, valores, datas, cargos ou empresas. Se não houver indício sobre um tema, deixe a lista vazia. Não faça julgamentos sobre saúde, religião, política ou vida íntima.".to_string(),
        user: format!(
            "Histórico de WhatsApp com {contact} (mais antigas primeiro; \"Eu\" sou a Betinhos):\n{}\n\nResponda só com JSON neste formato:\n{{\"resumo\": \"<quem é {contact} para a Betinhos, em até 2 frases>\", \"trabalho\": [\"<empresa, cargo, tipo de serviço que usa, rotas, frequência, quem decide>\"], \"comportamento\": [\"<como se comunica: horários, rapidez, canal preferido, antecedência dos pedidos, mudanças de última hora>\"], \"personalidade\": [\"<tom, exigências, preferências, o que agrada ou incomoda>\"], \"pagamento\": [\"<forma, prazo, pontualidade, faturamento, negociação de preço, pendências citadas>\"], \"atencao\": [\"<cuidados para o próximo atendimento: riscos, reclamações, combinados em aberto>\"]}}\nUse de 0 a 5 itens por lista, cada um com até 20 palavras.",
            transcript(contact, messages, true, window)
        ),
    }
}

/// JSON entre o primeiro `{` e o último `}` (ou o texto inteiro); `None` quando não é um objeto legível.
fn json_object(raw: &str) -> Option<serde_json::Map<String, Value>> {
    let start = raw.find('{');
    let end = raw.rfind('}');
    let slice_ = match (start, end) {
        (Some(s), Some(e)) if e > s => &raw[s..=e],
        _ => raw,
    };
    match serde_json::from_str::<Value>(slice_) {
        Ok(Value::Object(o)) => Some(o),
        Ok(_) => Some(Default::default()),
        Err(_) => None,
    }
}

fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => collapse_ws(trim(s)),
        _ => String::new(),
    }
}

fn list_of(v: Option<&Value>, max: usize) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a.iter().map(|x| text_of(Some(x))).filter(|s| !s.is_empty()).take(max).collect(),
        _ => Vec::new(),
    }
}

pub fn parse_persona(raw: &str) -> Result<Persona, String> {
    const ERR: &str = "A IA não devolveu um perfil legível. Tente de novo.";
    let data = json_object(raw).ok_or(ERR)?;
    let persona = Persona {
        resumo: text_of(data.get("resumo")),
        trabalho: list_of(data.get("trabalho"), 5),
        comportamento: list_of(data.get("comportamento"), 5),
        personalidade: list_of(data.get("personalidade"), 5),
        pagamento: list_of(data.get("pagamento"), 5),
        atencao: list_of(data.get("atencao"), 5),
    };
    let any_list = [&persona.trabalho, &persona.comportamento, &persona.personalidade, &persona.pagamento, &persona.atencao].iter().any(|l| !l.is_empty());
    if persona.resumo.is_empty() && !any_list {
        return Err(ERR.to_string());
    }
    Ok(persona)
}

/// Resumo de uma mensagem de voz: bater o olho e saber do que se trata e o que fazer.
#[derive(Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct AudioSummary {
    pub assunto: String,
    pub pontos: Vec<String>,
    pub tratativa: String,
    pub prioridade: Priority,
    pub motivo: String,
}

pub fn audio_summary_prompt(contact: &str, transcript: &str) -> Prompt {
    let prioridades = PRIORITIES.iter().map(|p| format!("- {}: {}", p.as_str(), p.criteria())).collect::<Vec<_>>().join("\n");
    Prompt {
        system: "Você organiza mensagens de voz recebidas no WhatsApp pela Betinhos Executive Service (transporte executivo terrestre). Seja fiel ao áudio: não invente nomes, valores, horários, endereços ou placas. Escreva em português do Brasil, frases curtas.".to_string(),
        user: format!(
            "Transcrição do áudio de {contact}:\n\"\"\"\n{}\n\"\"\"\n\nCritérios de prioridade:\n{prioridades}\n\nResponda só com JSON neste formato:\n{{\"assunto\": \"<do que se trata, em até 10 palavras>\", \"pontos\": [\"<ponto principal: pedidos, datas, horários, locais, valores e nomes citados>\", \"...\"], \"tratativa\": \"<o que eu devo fazer agora, em 1 frase; ou \\\"nenhuma ação necessária\\\">\", \"prioridade\": \"alta\" | \"media\" | \"baixa\", \"motivo\": \"<por que essa prioridade, em até 12 palavras>\"}}\nUse de 1 a 6 pontos.",
            slice(transcript, 12000)
        ),
    }
}

pub fn parse_audio_summary(raw: &str) -> Result<AudioSummary, String> {
    const ERR: &str = "A IA não devolveu um resumo legível. Tente de novo.";
    let data = json_object(raw).ok_or(ERR)?;
    let pontos = list_of(data.get("pontos"), 6);
    let prioridade = Priority::parse(&text_of(data.get("prioridade"))).unwrap_or(Priority::Media);
    let assunto = text_of(data.get("assunto"));
    if assunto.is_empty() && pontos.is_empty() {
        return Err(ERR.to_string());
    }
    let assunto = if assunto.is_empty() { pontos[0].clone() } else { assunto };
    Ok(AudioSummary { assunto, pontos, tratativa: text_of(data.get("tratativa")), prioridade, motivo: text_of(data.get("motivo")) })
}
