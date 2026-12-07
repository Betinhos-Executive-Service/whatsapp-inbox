//! Preferências do app (settings "prefs"), porte de `server/prefs.ts`.

use inbox_core::Store;
use serde_json::{Map, Value, json};

static DEFAULTS: std::sync::LazyLock<Map<String, Value>> = std::sync::LazyLock::new(|| {
    let v = json!({
        "notifyEnabled": true,
        "notifySound": true,
        "notifyPreview": true,
        "quietStart": null,
        "quietEnd": null,
        "startWithWindows": false,
        "startMinimized": true,
        "sendTyping": false,
        "theme": "system",
        "useStatus": true,
        "useLabels": true,
        "useAiClassify": true,
        "usePriority": true,
        "usePersona": true,
        "useClaudeAgent": true,
    });
    v.as_object().cloned().unwrap()
});

pub fn defaults() -> Map<String, Value> {
    DEFAULTS.clone()
}

fn valid_hhmm(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => {
            let b = s.as_bytes();
            b.len() == 5
                && b[2] == b':'
                && matches!((b[0], b[1]), (b'0'..=b'1', b'0'..=b'9') | (b'2', b'0'..=b'3'))
                && (b'0'..=b'5').contains(&b[3])
                && b[4].is_ascii_digit()
        }
        _ => false,
    }
}

/// Valor aceito para a chave (mesmas regras do zod de `prefsSchema`).
pub fn valid(key: &str, v: &Value) -> bool {
    match key {
        "quietStart" | "quietEnd" => valid_hhmm(v),
        "theme" => matches!(v.as_str(), Some("system" | "light" | "dark")),
        k if DEFAULTS.contains_key(k) => v.is_boolean(),
        _ => false,
    }
}

/// Como `prefsSchema.partial().safeParse`: qualquer campo inválido descarta tudo o que foi salvo.
pub fn read(store: &Store) -> Map<String, Value> {
    let mut out = defaults();
    let saved: Value = match store.get_setting("prefs").ok().flatten() {
        Some(s) => match serde_json::from_str(&s) {
            Ok(v) => v,
            Err(_) => return out,
        },
        None => json!({}),
    };
    let Value::Object(saved) = saved else { return out };
    if saved.iter().any(|(k, v)| out.contains_key(k) && !valid(k, v)) {
        return out;
    }
    for (k, v) in saved {
        if out.contains_key(&k) {
            out.insert(k, v);
        }
    }
    out
}

pub fn save(store: &Store, patch: Map<String, Value>) -> anyhow::Result<Map<String, Value>> {
    let mut next = read(store);
    for (k, v) in patch {
        next.insert(k, v);
    }
    store.set_setting("prefs", Some(&serde_json::to_string(&next)?))?;
    Ok(next)
}
