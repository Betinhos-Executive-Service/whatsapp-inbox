//! Texto das notificações (porte de `desktop/notifications.ts`): funções puras, para testar.

use std::collections::HashMap;

use serde_json::Value;

const MAX: usize = 180;

/// Etiquetas de mídia geradas pelo servidor → rótulo amigável no toast.
const LABELS: [(&str, &str); 9] = [
    ("Imagem", "📷 Foto"),
    ("Vídeo", "🎥 Vídeo"),
    ("GIF", "🎞️ GIF"),
    ("Arquivo de áudio", "🎵 Áudio"),
    ("Figurinha", "Figurinha"),
    ("Localização", "📍 Localização"),
    ("Contato", "👤 Contato"),
    ("Contatos", "👤 Contato"),
    ("Enquete", "📊 Enquete"),
];
const TAGS: [&str; 11] = ["Imagem", "Vídeo", "GIF", "Áudio", "Arquivo de áudio", "Documento", "Figurinha", "Localização", "Contatos", "Contato", "Enquete"];

fn duration(s: f64) -> String {
    format!("{}:{:02}", (s / 60.0).floor() as u64, (s % 60.0).round() as u64)
}

/// Corpo do toast. `text` é o da mensagem; `seconds` a duração do áudio, se houver.
pub fn body(text: &str, seconds: Option<f64>, preview: bool) -> String {
    if !preview {
        return "Nova mensagem".into();
    }
    // Primeira etiqueta "[Tag]" do texto; dali até o fim vira o rótulo + o que veio depois.
    let hit = TAGS.iter().filter_map(|t| text.find(&format!("[{t}]")).map(|i| (i, *t))).min_by_key(|(i, _)| *i);
    let out = match hit {
        None => text.to_string(),
        Some((i, tag)) => {
            let after = &text[i + tag.len() + 2..];
            let (space, rest) = after.strip_prefix(' ').map_or(("", after), |r| (" ", r));
            let label = match tag {
                "Documento" => format!("📄 {}", if rest.is_empty() { "Documento" } else { rest }),
                "Áudio" => format!("🎤 Áudio{}{space}{rest}", seconds.filter(|s| *s > 0.0).map(|s| format!(" {}", duration(s))).unwrap_or_default()),
                _ => format!("{}{space}{rest}", LABELS.iter().find(|(t, _)| *t == tag).map_or("", |(_, l)| l)),
            };
            format!("{}{label}", &text[..i])
        }
    };
    if out.chars().count() > MAX { format!("{}…", out.chars().take(MAX - 1).collect::<String>()) } else { out }
}

/// Só mensagem recebida, de conversa que não está trancada (nem com a pasta aberta), arquivada nem silenciada (como o `notify` do
/// `server/app.ts`): silenciada é `mutedUntil` (ms) no futuro; silêncio vencido volta a avisar.
/// Aviso do sistema (`kind` "system": "X mudou a foto do grupo", "aguardando mensagem") não vira toast:
/// o Node só avisava mensagem de gente, e o evento SSE não diz se o aviso é ao vivo.
pub fn should_notify(chat: &Value, message: &Value, now: u64) -> bool {
    message["fromMe"] != true && message["kind"].as_str() != Some("system") && chat["archived"] != true && chat["locked"] != true && !is_muted(chat, now as i64)
}

pub fn is_urgent(chat: &Value) -> bool {
    chat["ai"]["priority"].as_str() == Some("alta")
}

pub fn title(chat: &Value, count: u32) -> String {
    let name = chat["name"].as_str().unwrap_or("");
    let base = if count > 1 { format!("{name} · {count} novas") } else { name.to_string() };
    if is_urgent(chat) { format!("Urgente · {base}") } else { base }
}

/// Mensagens novas desde a última vez que a conversa foi aberta ou lida.
#[derive(Default)]
pub struct UnreadCounter(HashMap<String, u32>);

impl UnreadCounter {
    pub fn bump(&mut self, key: &str) -> u32 {
        let n = self.0.entry(key.to_string()).or_insert(0);
        *n += 1;
        *n
    }
    pub fn clear(&mut self, key: &str) {
        self.0.remove(key);
    }
    pub fn get(&self, key: &str) -> u32 {
        self.0.get(key).copied().unwrap_or(0)
    }
}

/// Conversa silenciada agora (`mutedUntil` no futuro; "para sempre" é um valor bem grande).
pub fn is_muted(chat: &Value, now_ms: i64) -> bool {
    chat["mutedUntil"].as_f64().is_some_and(|until| until > now_ms as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn muted() {
        assert!(is_muted(&json!({ "mutedUntil": 2_000 }), 1_000));
        assert!(is_muted(&json!({ "mutedUntil": 8_640_000_000_000_000i64 }), 1_000));
        assert!(!is_muted(&json!({ "mutedUntil": 500 }), 1_000));
        assert!(!is_muted(&json!({ "mutedUntil": null }), 1_000));
        assert!(!is_muted(&json!({}), 1_000));
    }

    #[test]
    fn labels_and_privacy() {
        assert_eq!(body("[Imagem] olha isso", None, true), "📷 Foto olha isso");
        assert_eq!(body("[Documento] contrato.pdf", None, true), "📄 contrato.pdf");
        assert_eq!(body("[Áudio]", Some(75.0), true), "🎤 Áudio 1:15");
        assert_eq!(body("[Contatos] 2", None, true), "👤 Contato 2");
        assert_eq!(body("oi", None, true), "oi");
        assert_eq!(body("segredo", None, false), "Nova mensagem");
        assert_eq!(body(&"a".repeat(300), None, true).chars().count(), 180);
    }

    #[test]
    fn titles() {
        let chat = json!({"name": "Ana", "ai": {"priority": "alta"}});
        assert_eq!(title(&chat, 3), "Urgente · Ana · 3 novas");
        assert_eq!(title(&json!({"name": "Ana"}), 1), "Ana");
        let mut c = UnreadCounter::default();
        assert_eq!(c.bump("a:x"), 1);
        assert_eq!(c.bump("a:x"), 2);
        c.clear("a:x");
        assert_eq!(c.get("a:x"), 0);
    }

    #[test]
    fn muted_archived_and_own_messages_do_not_notify() {
        let now = 1_000_000;
        let msg = json!({"fromMe": false});
        assert!(should_notify(&json!({"jid": "a"}), &msg, now));
        assert!(should_notify(&json!({"mutedUntil": null}), &msg, now));
        // Silêncio vencido avisa de novo; o "muted" antigo (campo que não existe) não silencia nada.
        assert!(should_notify(&json!({"mutedUntil": now - 1}), &msg, now));
        assert!(should_notify(&json!({"mutedUntil": now}), &msg, now));
        assert!(!should_notify(&json!({"mutedUntil": now + 60_000}), &msg, now));
        assert!(!should_notify(&json!({"mutedUntil": 8_640_000_000_000_000_i64}), &msg, now));
        assert!(!should_notify(&json!({"archived": true}), &msg, now));
        assert!(!should_notify(&json!({"locked": true}), &msg, now));
        assert!(!should_notify(&json!({}), &json!({"fromMe": true}), now));
    }

    #[test]
    fn system_notices_do_not_notify() {
        let chat = json!({"jid": "g@g.us"});
        assert!(!should_notify(&chat, &json!({"fromMe": false, "kind": "system", "text": "Ana mudou a foto do grupo"}), 1));
        assert!(should_notify(&chat, &json!({"fromMe": false, "kind": "text"}), 1));
        assert!(should_notify(&chat, &json!({"fromMe": false, "kind": "image"}), 1));
    }
}
