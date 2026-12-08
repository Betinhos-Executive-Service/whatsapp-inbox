//! Tradução de mensagens, porte de `server/lang.ts` e `server/translate.ts`: detecção local do idioma (sem
//! dependência nem chamada de rede), prompts, leitura da resposta da IA e cache em disco por conversa e
//! mensagem (`data/translations/<jid>/<id>.json`, o mesmo arquivo que o servidor Node lê e grava).

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Result, anyhow};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::prompts::Prompt;

/// Idiomas aceitos (ISO 639-1) e seus nomes em pt-BR, na ordem da lista das Configurações.
pub const LANGUAGES: [(&str, &str); 10] = [
    ("pt", "português"),
    ("en", "inglês"),
    ("es", "espanhol"),
    ("fr", "francês"),
    ("it", "italiano"),
    ("de", "alemão"),
    ("zh", "chinês"),
    ("ja", "japonês"),
    ("ar", "árabe"),
    ("ru", "russo"),
];
pub const DEFAULT_LANGUAGE: &str = "pt";

pub fn is_language(v: &str) -> bool {
    LANGUAGES.iter().any(|(code, _)| *code == v)
}

/// `{ "pt": "português", ... }` na ordem da lista (o `languages` do estado).
pub fn languages_json() -> Value {
    Value::Object(LANGUAGES.iter().map(|(c, n)| (c.to_string(), json!(n))).collect())
}

fn language_name(code: &str) -> &str {
    LANGUAGES.iter().find(|(c, _)| *c == code).map(|(_, n)| *n).unwrap_or(code)
}

/// Menos letras que isso não vale uma chamada à IA ("ok", "bom dia", "thanks").
pub const MIN_LETTERS: usize = 12;
/// Escritas sem espaço entre palavras dizem muito em poucos caracteres.
const MIN_LETTERS_CJK: usize = 4;
/// Detecção incerta: abaixo disso não vale chamar a IA.
const MIN_WORDS_UNCERTAIN: usize = 6;

// Palavras comuns por idioma (as mesmas de `lang.ts`). Ficam de fora as que se repetem em mais de um idioma.
const STOPWORDS: [(&str, &str); 6] = [
    ("pt", "não você voce está estou obrigado obrigada bom boa tudo bem pra então também já são tem vou preciso gostaria com uma mais os dia tarde noite seu sua meu minha nosso hoje amanhã aqui ele ela isso esse essa foi ser só até às ao dos das em olá oi pode podem posso poderia confirmar confirma confirmo horário horas hora qual quais quanto quando onde sim favor desculpe desculpa chegada saída reserva motorista carro viagem voo endereço combinado certo perfeito ótimo claro ainda ficou fica estava estamos estão temos tenho do na nas pelo pela sairá depois agora"),
    ("en", "the and you your is are was we they have has with for this that what will would please thank thanks hello hi need can could from not be to of it my our at tomorrow today pickup airport flight when where how just but if on good morning evening does did am here there time confirm confirmed booking driver car trip arrive arrival address yes thanks okay sure great about after before"),
    ("es", "el los las y pero muy más hola gracias buenos buenas días necesito quiero puedo estoy mañana hoy aquí usted tengo tiene hay por favor su mi nos está están cuando donde cómo también sí claro vale perfecto reserva conductor viaje vuelo dirección hora llegada puede pueden podría confirmar"),
    ("fr", "les des une et est je vous nous pas pour dans avec cette mais bonjour merci plaît besoin voudrais demain suis sont très aussi où comment votre notre mon mes ça il elle oui d'accord réservation chauffeur voiture voyage vol adresse heure arrivée pouvez confirmer"),
    ("it", "il lo gli che non per sono è ho ha ciao grazie buongiorno buonasera prego vorrei bisogno domani oggi molto anche come quando dove questo questa mio mia nostro vostro più già sì va bene perfetto prenotazione autista macchina viaggio volo indirizzo ora arrivo può confermare"),
    ("de", "der die das und ist nicht ich du sie wir ihr mit für von auf ein eine einen bitte danke hallo guten morgen tag abend brauche möchte können heute hier auch aber wie wann wo noch dass sind haben habe ja nein gut genau fahrer auto fahrt flug adresse uhr ankunft können bestätigen reservierung"),
];

static LETTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}").unwrap());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}+").unwrap());
static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:https?://|www\.)\S+").unwrap());
static KANA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Hiragana}\p{Katakana}]").unwrap());
static HAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Han}").unwrap());
static ARABIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Arabic}").unwrap());
static CYRILLIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Cyrillic}").unwrap());

fn letters(text: &str) -> usize {
    LETTER.find_iter(text).count()
}
fn strip_links(text: &str) -> String {
    LINK.replace_all(text, " ").into_owned()
}

/// Idioma provável do texto, ou `None` se incerto. Escrita Unicode primeiro; depois palavras comuns.
pub fn detect_language(text: &str) -> Option<&'static str> {
    let t = strip_links(text);
    let total = letters(&t);
    if total == 0 {
        return None;
    }
    let share = |re: &Regex| re.find_iter(&t).count() as f64 / total as f64;
    if share(&KANA) >= 0.1 {
        return Some("ja");
    }
    if share(&HAN) >= 0.3 {
        return Some("zh");
    }
    if share(&ARABIC) >= 0.3 {
        return Some("ar");
    }
    if share(&CYRILLIC) >= 0.3 {
        return Some("ru");
    }
    let lower = t.to_lowercase();
    let tokens: Vec<&str> = WORD.find_iter(&lower).map(|m| m.as_str()).collect();
    let mut score: Vec<(&'static str, usize)> = STOPWORDS.iter().map(|(lang, list)| (*lang, tokens.iter().filter(|w| list.split(' ').any(|s| s == **w)).count())).collect();
    // Letras que só existem (ou quase) em um idioma.
    let bump = |score: &mut Vec<(&'static str, usize)>, lang: &str| {
        if let Some(s) = score.iter_mut().find(|(l, _)| *l == lang) {
            s.1 += 2;
        }
    };
    if lower.contains(['ñ', '¿', '¡']) {
        bump(&mut score, "es");
    }
    if lower.contains('ß') {
        bump(&mut score, "de");
    }
    if lower.contains(['ã', 'õ']) {
        bump(&mut score, "pt");
    }
    // Ordenação estável, como o `sort` do JS: empate fica na ordem da lista.
    score.sort_by(|a, b| b.1.cmp(&a.1));
    let (best, second) = (score[0], score[1]);
    if best.1 >= 2 && best.1 > second.1 { Some(best.0) } else { None }
}

/// Vale chamar a IA para traduzir esta mensagem recebida para `target`?
/// Texto traduzível de uma recebida: o próprio texto, ou a legenda da mídia (sem o rótulo "[Imagem]" e sem
/// o nome do arquivo). Vazio quando não há o que traduzir. Igual a `translatableText` em `server/lang.ts`.
pub fn translatable_text(from_me: bool, deleted: bool, kind: &str, text: &str, media: Option<&serde_json::Value>) -> String {
    if from_me || deleted {
        return String::new();
    }
    let Some(media) = media else {
        return if kind == "text" { text.trim().to_string() } else { String::new() };
    };
    let mut caption = text;
    if let Some(rest) = caption.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        caption = rest[end + 1..].trim_start();
    }
    if let Some(file) = media.get("fileName").and_then(|f| f.as_str()).filter(|f| !f.is_empty())
        && let Some(rest) = caption.strip_prefix(file)
    {
        caption = rest;
    }
    caption.trim().to_string()
}

pub fn should_translate(text: &str, target: &str) -> bool {
    let t = strip_links(text);
    let n = letters(&t);
    let detected = detect_language(&t);
    let min = if matches!(detected, Some("zh" | "ja")) { MIN_LETTERS_CJK } else { MIN_LETTERS };
    if n < min {
        return false;
    }
    match detected {
        Some(lang) => lang != target,
        // Incerto: a IA só decide em texto com 6+ palavras; o cache guarda "não precisa".
        None => WORD.find_iter(&t).count() >= MIN_WORDS_UNCERTAIN,
    }
}

/// Idioma dominante de várias mensagens (as últimas do contato); `None` se nenhuma deu para detectar.
pub fn dominant_language(texts: &[String]) -> Option<&'static str> {
    let mut votes: Vec<(&'static str, usize)> = Vec::new();
    for text in texts {
        if let Some(lang) = detect_language(text) {
            match votes.iter_mut().find(|(l, _)| *l == lang) {
                Some(v) => v.1 += 1,
                None => votes.push((lang, 1)),
            }
        }
    }
    votes.sort_by(|a, b| b.1.cmp(&a.1));
    if !votes.is_empty() && (votes.len() == 1 || votes[0].1 > votes[1].1) {
        return Some(votes[0].0);
    }
    // Mensagens curtas demais sozinhas: juntas costumam dizer mais.
    detect_language(&texts.join("\n"))
}

const RULES: &str = "Preserve emojis, nomes próprios, números, horários, endereços, links, quebras de linha e a formatação do WhatsApp (*negrito*, _itálico_). Não explique, não acrescente nem omita informações.";

/// Recebida: traduz para o idioma padrão. Se já estiver nele, devolve texto vazio.
pub fn translate_incoming_prompt(text: &str, target: &str) -> Prompt {
    let name = language_name(target);
    Prompt {
        system: format!(
            "Você traduz mensagens de WhatsApp. Traduza para {name}. {RULES}\nResponda só com JSON neste formato: {{\"from\":\"<código ISO 639-1 do idioma original>\",\"text\":\"<tradução>\"}}. Se a mensagem já estiver em {name}, responda {{\"from\":\"{target}\",\"text\":\"\"}}."
        ),
        user: text.into(),
    }
}

/// Envio: traduz o que a pessoa escreveu para o idioma do contato, mantendo o tom.
pub fn translate_outgoing_prompt(text: &str, target: &str) -> Prompt {
    let name = language_name(target);
    Prompt {
        system: format!(
            "Você traduz mensagens de WhatsApp que eu vou enviar a um contato. Traduza para {name}, mantendo o tom (formal ou informal) e o sentido do original. {RULES}\nResponda só com JSON neste formato: {{\"from\":\"<código ISO 639-1 do idioma original>\",\"text\":\"<tradução>\"}}. Se o texto já estiver em {name}, devolva-o igual em \"text\"."
        ),
        user: text.into(),
    }
}

/// Lê o JSON da IA, com tolerância a cercas ```json e texto antes ou depois.
pub fn parse_translation(raw: &str) -> Result<(String, String)> {
    let unreadable = || anyhow!("A IA não devolveu uma tradução legível. Tente de novo.");
    let body = match (raw.find('{'), raw.rfind('}')) {
        (Some(a), Some(b)) if b > a => &raw[a..=b],
        _ => raw,
    };
    let data: Value = serde_json::from_str(body).map_err(|_| unreadable())?;
    let text = data.get("text").and_then(Value::as_str).ok_or_else(unreadable)?;
    let from = data.get("from").and_then(Value::as_str).map(|f| f.trim().to_lowercase().chars().take(2).collect()).unwrap_or_default();
    Ok((from, text.trim().to_string()))
}

/// Limite de saída da DeepSeek: proporcional ao texto (o JSON repete o original traduzido). O `length` do JS
/// conta unidades UTF-16.
pub fn deepseek_min_tokens(user: &str) -> i64 {
    (user.encode_utf16().count().div_ceil(2) as i64 + 200).min(4000)
}

// ---- cache em disco: data/translations/<jid>/<id>.json

/// `text` vazio = a mensagem não precisava de tradução (já no idioma alvo): não chama a IA de novo.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Translation {
    pub from: String,
    pub to: String,
    pub text: String,
}

/// `part.replace(/[^\w@.-]/g, "_").replace(/^\.+/, "_")`; o regex do JS (sem `u`) troca cada unidade UTF-16.
fn safe(part: &str) -> String {
    let mut out = String::new();
    for c in part.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '@' | '.' | '-') {
            out.push(c);
        } else {
            for _ in 0..c.len_utf16() {
                out.push('_');
            }
        }
    }
    let dots = out.len() - out.trim_start_matches('.').len();
    if dots > 0 { format!("_{}", &out[dots..]) } else { out }
}

fn file(dir: &Path, jid: &str, id: &str) -> PathBuf {
    dir.join(safe(jid)).join(format!("{}.json", safe(id)))
}

fn read_translation(raw: &str) -> Option<Translation> {
    let data: Value = serde_json::from_str(raw).ok()?;
    let text = data.get("text")?.as_str()?;
    let to = data.get("to")?.as_str()?;
    let from = data.get("from").and_then(Value::as_str).unwrap_or("");
    Some(Translation { from: from.into(), to: to.into(), text: text.into() })
}

pub async fn cached_translation(dir: &Path, jid: &str, id: &str) -> Option<Translation> {
    read_translation(&tokio::fs::read_to_string(file(dir, jid, id)).await.ok()?)
}

/// Traduções em cache da conversa para o idioma `to`, por id da mensagem (só as que têm texto).
pub async fn cached_translations(dir: &Path, jid: &str, to: &str) -> Map<String, Value> {
    let mut out = Map::new();
    let Ok(mut entries) = tokio::fs::read_dir(dir.join(safe(jid))).await else { return out };
    let mut found: Vec<(String, Translation)> = Vec::new();
    while let Ok(Some(e)) = entries.next_entry().await {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_suffix(".json") else { continue };
        // Arquivo parcial ou inválido: ignora.
        if let Ok(raw) = tokio::fs::read_to_string(e.path()).await
            && let Some(t) = read_translation(&raw)
            && !t.text.is_empty()
            && t.to == to
        {
            found.push((id.to_string(), t));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    for (id, t) in found {
        out.insert(id, json!({ "from": t.from, "text": t.text }));
    }
    out
}

pub async fn save_translation(dir: &Path, jid: &str, id: &str, value: &Translation) -> Result<()> {
    let target = file(dir, jid, id);
    tokio::fs::create_dir_all(dir.join(safe(jid))).await?;
    // Arquivo temporário único: a fila automática e o botão podem gravar a mesma mensagem ao mesmo tempo.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut part = target.clone().into_os_string();
    part.push(format!(".{}.{}.part", std::process::id(), SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    tokio::fs::write(&part, serde_json::to_string(value)?).await?;
    tokio::fs::rename(&part, &target).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Os mesmos casos de `tests/translate.test.ts`.
    #[test]
    fn texto_traduzivel() {
        let none = serde_json::json!({ "fileName": null });
        let pdf = serde_json::json!({ "fileName": "invoice.pdf" });
        assert_eq!(translatable_text(false, false, "text", " Good morning, see you at the hotel ", None), "Good morning, see you at the hotel");
        assert_eq!(translatable_text(false, false, "image", "[Imagem] Thank you! The payment was executed", Some(&none)), "Thank you! The payment was executed");
        assert_eq!(translatable_text(false, false, "document", "[Documento] invoice.pdf Please check the invoice", Some(&pdf)), "Please check the invoice");
        assert_eq!(translatable_text(false, false, "image", "[Imagem]", Some(&none)), "");
        assert_eq!(translatable_text(true, false, "text", "Good morning", None), "");
        assert_eq!(translatable_text(false, true, "text", "Good morning", None), "");
        assert_eq!(translatable_text(false, false, "call", "Chamada de voz perdida", None), "");
    }

    #[test]
    fn detecta_idiomas() {
        assert_eq!(detect_language("Bom dia, preciso de um carro amanhã para o aeroporto, obrigado"), Some("pt"));
        assert_eq!(detect_language("Hello, I need a car tomorrow at the airport please, thank you"), Some("en"));
        assert_eq!(detect_language("Hola, necesito un coche para mañana en el aeropuerto, gracias"), Some("es"));
        assert_eq!(detect_language("Bonjour, je voudrais une voiture demain pour aller à l'aéroport, merci"), Some("fr"));
        assert_eq!(detect_language("Ciao, vorrei una macchina domani per l'aeroporto, grazie"), Some("it"));
        assert_eq!(detect_language("Guten Morgen, ich brauche morgen ein Auto zum Flughafen, bitte"), Some("de"));
        // Português de agenda com nomes estrangeiros: "do", "no" e "hotel" não contam como inglês.
        assert_eq!(detect_language("Joaquin agenda: 7h sairá do hotel, Said e Sarah no carro do motorista, depois do check-in vai para o evento"), Some("pt"));
        assert_eq!(detect_language("Do you need the driver at the hotel tomorrow?"), Some("en"));
        assert_eq!(detect_language("Здравствуйте, мне нужна машина завтра"), Some("ru"));
        assert_eq!(detect_language("你好，我明天需要一辆去机场的车"), Some("zh"));
        assert_eq!(detect_language("こんにちは、明日空港まで車が必要です"), Some("ja"));
        assert_eq!(detect_language("مرحبا أحتاج سيارة غدا إلى المطار"), Some("ar"));
        for t in ["ok", "ok obrigado", "👍👍🙏", "https://exemplo.com/abc/def"] {
            assert_eq!(detect_language(t), None, "{t}");
        }
    }

    #[test]
    fn decide_se_traduz() {
        assert!(!should_translate("Thanks a lot!", "pt"));
        assert!(!should_translate("👍👍🙏🙏👍👍🙏🙏👍👍🙏🙏👍", "pt"));
        assert!(!should_translate("https://exemplo.com/um/caminho/bem/longo/aqui", "pt"));
        assert!(!should_translate("Preciso de um carro amanhã às oito horas", "pt"));
        assert!(!should_translate("Hello, I need a car tomorrow at the airport please", "en"));
        assert!(!should_translate("Pode confirmar o horário?", "pt"));
        assert!(!should_translate("Xyzzy plugh frobnicate quux", "pt"));
        assert!(should_translate("Hello, I need a car tomorrow at the airport please", "pt"));
        assert!(should_translate("Здравствуйте, мне нужна машина завтра", "pt"));
        assert!(should_translate("你好，我明天需要接机", "pt"));
    }

    #[test]
    fn idioma_dominante() {
        let t = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(dominant_language(&t(&["Hello there, thank you", "ok", "Thanks for the booking, see you tomorrow"])), Some("en"));
        assert_eq!(dominant_language(&t(&["ok", "👍"])), None);
    }

    #[test]
    fn le_resposta_da_ia() {
        assert_eq!(parse_translation(r#"{"from":"en","text":" Olá "}"#).unwrap(), ("en".into(), "Olá".into()));
        assert_eq!(parse_translation("```json\n{\"from\":\"EN-us\",\"text\":\"Oi\"}\n```").unwrap(), ("en".into(), "Oi".into()));
        assert_eq!(parse_translation(r#"Claro: {"from":"es","text":""} pronto"#).unwrap(), ("es".into(), String::new()));
        assert!(parse_translation("sem json").is_err());
        assert!(parse_translation(r#"{"from":"en"}"#).is_err());
    }

    #[test]
    fn prompts_iguais_ao_node() {
        let p = translate_incoming_prompt("Hi", "pt");
        assert!(p.system.starts_with("Você traduz mensagens de WhatsApp. Traduza para português. Preserve emojis"));
        assert!(p.system.ends_with(r#"Se a mensagem já estiver em português, responda {"from":"pt","text":""}."#));
        let o = translate_outgoing_prompt("Oi", "en");
        assert!(o.system.contains("Traduza para inglês, mantendo o tom"));
        assert!(o.system.ends_with(r#"devolva-o igual em "text"."#));
        assert_eq!(deepseek_min_tokens("abc"), 202);
        assert_eq!(deepseek_min_tokens(&"x".repeat(20000)), 4000);
    }

    #[test]
    fn nome_seguro_no_disco() {
        assert_eq!(safe("55@s.whatsapp.net"), "55@s.whatsapp.net");
        assert_eq!(safe(".."), "_");
        assert_eq!(safe("../../x"), "__.._x");
        assert_eq!(safe("a😀"), "a__");
    }

    #[tokio::test]
    async fn cache_guarda_nao_precisa_e_nao_sai_da_pasta() {
        let dir = std::env::temp_dir().join(format!("inbox-translate-{}", std::process::id())).join("translations");
        let jid = "55@s.whatsapp.net";
        assert_eq!(cached_translation(&dir, jid, "A1").await, None);
        save_translation(&dir, jid, "A1", &Translation { from: "en".into(), to: "pt".into(), text: "Olá".into() }).await.unwrap();
        save_translation(&dir, jid, "A2", &Translation { from: "pt".into(), to: "pt".into(), text: String::new() }).await.unwrap();
        assert_eq!(cached_translation(&dir, jid, "A2").await.unwrap().text, "");
        assert_eq!(Value::Object(cached_translations(&dir, jid, "pt").await), json!({ "A1": { "from": "en", "text": "Olá" } }));
        assert!(cached_translations(&dir, "outra", "pt").await.is_empty());
        save_translation(&dir, "..", "../../x", &Translation { from: "en".into(), to: "pt".into(), text: "ok".into() }).await.unwrap();
        assert!(dir.join("_").join("__.._x.json").exists());
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}
