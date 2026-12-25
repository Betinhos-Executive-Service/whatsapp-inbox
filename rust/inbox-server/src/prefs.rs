//! Preferências do app (settings "prefs"), porte de `server/prefs.ts`.

use inbox_core::Store;
use inbox_core::inputs::{LabelInput, QuickReplyIn};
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
        "uiStyle": "classic",
        "accent": "blue",
        "textSize": "normal",
        "density": "comfortable",
        "corners": "rounded",
        "reduceMotion": false,
        "useStatus": true,
        "useLabels": true,
        "useAiClassify": true,
        "usePriority": true,
        "usePersona": true,
        "pushToTalk": { "enabled": false, "key": "Space" },
        "videoCalls": false,
        "camera": null,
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

/// `KeyboardEvent.code` da tecla de apertar para falar. Esc e Tab ficam livres para a tela.
fn valid_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= 40 && k.bytes().all(|b| b.is_ascii_alphanumeric()) && !matches!(k, "Escape" | "Tab")
}

/// Valor aceito para a chave (mesmas regras do zod de `prefsSchema`).
pub fn valid(key: &str, v: &Value) -> bool {
    match key {
        "quietStart" | "quietEnd" => valid_hhmm(v),
        "theme" => matches!(v.as_str(), Some("system" | "light" | "dark")),
        "uiStyle" => matches!(v.as_str(), Some("classic" | "minimal" | "glass")),
        "accent" => matches!(v.as_str(), Some("blue" | "green" | "purple" | "orange" | "graphite")),
        "textSize" => matches!(v.as_str(), Some("small" | "normal" | "large")),
        "density" => matches!(v.as_str(), Some("comfortable" | "compact")),
        "corners" => matches!(v.as_str(), Some("rounded" | "square")),
        "pushToTalk" => v["enabled"].is_boolean() && v["key"].as_str().is_some_and(valid_key) && v.as_object().is_some_and(|o| o.len() == 2),
        "camera" => v.is_null() || v.as_str().is_some_and(|id| !id.is_empty() && id.len() <= 500),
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

/// Configurações que pertencem ao número da conta e por isso não vão para uma conta nova.
const PER_NUMBER_SETTINGS: [&str; 3] = ["account", "contacts_backfill", "wa_version"];

fn travels(key: &str) -> bool {
    !PER_NUMBER_SETTINGS.contains(&key) && !key.starts_with("poll_lid")
}

/// Copia as configurações da conta de origem para a nova (porte de `exportSettings`/`importSettings`
/// de `server/app.ts`): todas as settings exceto as por número e `poll_lid*`, mais etiquetas e respostas
/// rápidas. As conversas não vão.
pub fn copy_settings(src: &Store, dst: &Store) -> anyhow::Result<()> {
    for (key, value) in src.list_settings()? {
        if travels(&key) {
            dst.set_setting(&key, Some(value.as_str()))?;
        }
    }
    let labels: Vec<LabelInput> = src
        .list_labels()?
        .into_iter()
        .map(|l| LabelInput { name: l.name, description: l.description, wa_id: Some(l.wa_id) })
        .collect();
    dst.save_labels(&labels)?;
    let replies: Vec<QuickReplyIn> = src.list_quick_replies()?.into_iter().map(|q| QuickReplyIn { shortcut: q.shortcut, text: q.text }).collect();
    dst.save_quick_replies(&replies)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(tag: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("inbox-prefs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Store::open(dir.join("t.db").to_str().unwrap()).unwrap()
    }

    #[test]
    fn conta_nova_recebe_tudo_menos_o_que_e_do_numero() {
        let (src, dst) = (open("src"), open("dst"));
        src.set_setting("prefs", Some(r#"{"uiStyle":"glass"}"#)).unwrap();
        src.set_setting("openai_extra", Some("x")).unwrap();
        src.set_setting("account", Some("5511999990000")).unwrap();
        src.set_setting("contacts_backfill", Some("1")).unwrap();
        src.set_setting("wa_version", Some("2.3000")).unwrap();
        src.set_setting("poll_lid_abc", Some("1")).unwrap();
        src.save_labels(&[
            LabelInput { name: "Novo".into(), description: "d1".into(), wa_id: Some(None) },
            LabelInput { name: "Antigo".into(), description: "d2".into(), wa_id: Some(Some("7".into())) },
        ])
        .unwrap();
        src.save_quick_replies(&[QuickReplyIn { shortcut: "/oi".into(), text: "Olá!".into() }]).unwrap();
        dst.set_setting("account", Some("outro")).unwrap();

        copy_settings(&src, &dst).unwrap();

        assert_eq!(read(&dst)["uiStyle"], "glass");
        assert_eq!(dst.get_setting("openai_extra").unwrap().as_deref(), Some("x"));
        assert_eq!(dst.get_setting("account").unwrap().as_deref(), Some("outro"));
        assert_eq!(dst.get_setting("contacts_backfill").unwrap(), None);
        assert_eq!(dst.get_setting("wa_version").unwrap(), None);
        assert_eq!(dst.get_setting("poll_lid_abc").unwrap(), None);
        let labels = dst.list_labels().unwrap();
        assert_eq!(labels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Novo", "Antigo"]);
        assert_eq!(labels[1].wa_id.as_deref(), Some("7"));
        let replies = dst.list_quick_replies().unwrap();
        assert_eq!((replies[0].shortcut.as_str(), replies[0].text.as_str()), ("/oi", "Olá!"));
    }

    #[test]
    fn aparencia_tem_padroes_e_valores_do_node() {
        let d = defaults();
        assert_eq!(d["uiStyle"], "classic");
        assert_eq!(d["accent"], "blue");
        assert_eq!(d["textSize"], "normal");
        assert_eq!(d["density"], "comfortable");
        assert_eq!(d["corners"], "rounded");
        assert_eq!(d["reduceMotion"], false);
        for (k, ok) in [("uiStyle", "glass"), ("accent", "graphite"), ("textSize", "large"), ("density", "compact"), ("corners", "square")] {
            assert!(valid(k, &json!(ok)), "{k}={ok}");
            assert!(!valid(k, &json!("nada")), "{k}");
            assert!(!valid(k, &json!(true)), "{k}");
        }
        assert!(valid("reduceMotion", &json!(true)));
        assert!(!valid("reduceMotion", &json!("sim")));
    }

    #[test]
    fn chamada_de_video_vem_desligada() {
        let s = open("video");
        assert!(read(&s)["videoCalls"] == false && !s.video_calls());
        let patch = crate::schemas::settings(&json!({ "prefs": { "videoCalls": true } })).unwrap().prefs.unwrap();
        save(&s, patch).unwrap();
        assert!(read(&s)["videoCalls"] == true && s.video_calls());
        assert!(crate::schemas::settings(&json!({ "prefs": { "videoCalls": "sim" } })).is_err());
    }

    #[test]
    fn camera_escolhida_e_um_id_ou_nada() {
        let s = open("camera");
        assert!(read(&s)["camera"].is_null());
        let patch = |v: Value| crate::schemas::settings(&json!({ "prefs": { "camera": v } }));
        for good in [json!("/dev/video0"), json!(null)] {
            save(&s, patch(good.clone()).unwrap().prefs.unwrap()).unwrap();
            assert_eq!(read(&s)["camera"], good);
        }
        for bad in [json!(""), json!(3), json!("x".repeat(501))] {
            assert!(patch(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn apertar_para_falar_vem_desligado_no_espaco() {
        assert_eq!(defaults()["pushToTalk"], json!({ "enabled": false, "key": "Space" }));
        assert!(valid("pushToTalk", &json!({ "enabled": true, "key": "ControlRight" })));
        for bad in [json!(true), json!({ "enabled": true }), json!({ "enabled": "sim", "key": "Space" }), json!({ "enabled": true, "key": "Escape" }), json!({ "enabled": true, "key": "a b" })] {
            assert!(!valid("pushToTalk", &bad), "{bad}");
        }
    }
}
