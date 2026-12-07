//! Aplica uma lista de operações do `Store` num banco e imprime o retorno de cada uma em JSON.
//! Uso: `ops <inbox.db> <ops.json>`; é o lado Rust de `bench/parity-store.mjs`.
//!
//! Cada operação é `{ "method": "addMessage", "args": [...], "now": 1700000000000 }`. O nome do método é o do `Store` do Node;
//! `now` vale como relógio da operação. Um argumento `{"$ref": [índice, "chave"]}` pega um campo do retorno de uma operação anterior.

use anyhow::{Result, anyhow};
use inbox_core::Store;
use inbox_core::inputs::*;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

struct Args<'a>(&'a [Value]);

impl Args<'_> {
    fn get(&self, i: usize) -> &Value {
        self.0.get(i).unwrap_or(&Value::Null)
    }
    fn s(&self, i: usize) -> Result<String> {
        self.get(i).as_str().map(str::to_string).ok_or_else(|| anyhow!("argumento {i} não é texto"))
    }
    fn os(&self, i: usize) -> Option<String> {
        self.get(i).as_str().map(str::to_string)
    }
    fn i(&self, i: usize) -> Result<i64> {
        self.get(i).as_i64().ok_or_else(|| anyhow!("argumento {i} não é inteiro"))
    }
    fn oi(&self, i: usize) -> Option<i64> {
        self.get(i).as_i64()
    }
    fn b(&self, i: usize) -> bool {
        self.get(i).as_bool().unwrap_or(false)
    }
    fn t<T: DeserializeOwned>(&self, i: usize) -> Result<T> {
        Ok(serde_json::from_value(self.get(i).clone())?)
    }
}

fn resolve(v: &Value, done: &[Value]) -> Value {
    match v {
        Value::Object(m) if m.len() == 1 && m.contains_key("$ref") => {
            let r = &m["$ref"];
            let idx = r[0].as_u64().unwrap_or(0) as usize;
            // Sem chave (null) vale o retorno inteiro.
            match (done.get(idx), r[1].as_str()) {
                (Some(o), Some(k)) => o.get(k).cloned().unwrap_or(Value::Null),
                (Some(o), None) => o.clone(),
                _ => Value::Null,
            }
        }
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), resolve(x, done))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(|x| resolve(x, done)).collect()),
        _ => v.clone(),
    }
}

fn j<T: serde::Serialize>(r: Result<T>) -> Result<Value> {
    Ok(serde_json::to_value(r?)?)
}

fn run(store: &Store, method: &str, a: &Args, now: Option<i64>) -> Result<Value> {
    match method {
        // leituras que o harness usa para inspecionar o estado
        "getChat" => j(store.get_chat(&a.s(0)?)),
        "getMessage" => j(store.get_message(&a.s(0)?, &a.s(1)?)),
        "hasChat" => j(store.has_chat(&a.s(0)?)),
        "contactName" => j(store.contact_name(&a.s(0)?)),
        "listContacts" => j(store.list_contacts()),
        "listStarred" => j(store.list_starred(a.oi(0).unwrap_or(300))),
        "search" => j(store.search(&a.s(0)?, a.oi(1).unwrap_or(50))),
        "searchInChat" => j(store.search_in_chat(&a.s(0)?, &a.s(1)?, a.oi(2).unwrap_or(500))),
        "listMessagesAround" => j(store.list_messages_around(&a.s(0)?, &a.s(1)?, a.oi(2).unwrap_or(20), a.oi(3).unwrap_or(1000))),
        "listChats" => j(store.list_chats(a.oi(0).unwrap_or(5000))),
        "listMessages" => j(store.list_messages(&a.s(0)?, a.oi(1), a.oi(2).unwrap_or(80))),
        "listLabels" => j(store.list_labels()),
        "listQuickReplies" => j(store.list_quick_replies()),
        "getSetting" => j(store.get_setting(&a.s(0)?)),
        "setSetting" => {
            store.set_setting(&a.s(0)?, a.os(1).as_deref())?;
            Ok(Value::Null)
        }
        "setKeepArchived" => {
            store.set_keep_archived(a.b(0));
            Ok(Value::Null)
        }
        // chats
        "chatHead" => j(store.chat_head(&a.s(0)?)),
        "ensureChat" => {
            store.ensure_chat(&a.s(0)?, &a.t::<Option<ChatInit>>(1)?.unwrap_or_default())?;
            Ok(Value::Null)
        }
        "setNames" => j(store.set_names(&a.s(0)?, &a.t(1)?)),
        "updateChat" => j(store.update_chat(&a.s(0)?, &a.t(1)?, now)),
        "clearMarkedUnread" => j(store.clear_marked_unread(&a.s(0)?)),
        "openChat" => j(store.open_chat(&a.s(0)?, now)),
        "setEphemeral" => j(store.set_ephemeral(&a.s(0)?, a.oi(1))),
        "markRead" => j(store.mark_read(&a.s(0)?)),
        "markReadElsewhere" => j(store.mark_read_elsewhere(&a.s(0)?, &a.t::<Vec<String>>(1)?, a.oi(2))),
        "saveClassification" => j(store.save_classification(&a.s(0)?, &a.t(1)?, now)),
        "saveClassificationError" => j(store.save_classification_error(&a.s(0)?, &a.s(1)?)),
        // mensagens
        "insertMessage" => j(store.insert_message(&a.t(0)?, a.b(1))),
        "fillWaiting" => j(store.fill_waiting(&a.t(0)?)),
        "dropWaiting" => j(store.drop_waiting(&a.s(0)?, &a.s(1)?)),
        "addMessage" => j(store.add_message(&a.t(0)?, a.b(1))),
        "recordVote" => j(store.record_vote(&a.s(0)?, &a.s(1)?, &a.s(2)?, &a.t::<Vec<String>>(3)?, now)),
        "pollRef" => j(store.poll_ref(&a.s(0)?, &a.s(1)?)),
        "lastIncomingIsLid" => j(store.last_incoming_is_lid(&a.s(0)?)),
        "pollChat" => j(store.poll_chat(&a.s(0)?)),
        "messageExtra" => j(store.message_extra(&a.s(0)?, &a.s(1)?)),
        "setStarred" => j(store.set_starred(&a.s(0)?, &a.s(1)?, a.b(2))),
        "setPin" => j(store.set_pin(&a.s(0)?, &a.s(1)?, a.oi(2), now)),
        "updateCall" => j(store.update_call(&a.s(0)?, &a.s(1)?, &a.s(2)?, &a.s(3)?, a.b(4))),
        "hasCallNear" => j(store.has_call_near(&a.s(0)?, a.i(1)?, a.oi(2))),
        "listStickers" => j(store.list_stickers(a.oi(0).unwrap_or(40) as usize)),
        "lidForPn" => j(store.lid_for_pn(&a.s(0)?)),
        "messageKey" => j(store.message_key(&a.s(0)?, &a.s(1)?)),
        "lastMessageKey" => j(store.last_message_key(&a.s(0)?)),
        "oldestMessageKey" => j(store.oldest_message_key(&a.s(0)?)),
        "markRevoked" => j(store.mark_revoked(&a.s(0)?, &a.s(1)?, now)),
        "deleteChat" => j(store.delete_chat(&a.s(0)?)),
        "deleteMessage" => j(store.delete_message(&a.s(0)?, &a.s(1)?)),
        "listMedia" => j(store.list_media(&a.s(0)?, a.t(1)?, a.oi(2), &a.t::<Option<MediaFilter>>(3)?.unwrap_or_default(), a.oi(4).unwrap_or(60))),
        "exportRows" => j(store.export_rows(&a.s(0)?)),
        "messageText" => j(store.message_text(&a.s(0)?, &a.s(1)?)),
        "rawMessage" => j(store.raw_message(&a.s(0)?)),
        "setSentAt" => j(store.set_sent_at(&a.s(0)?, &a.s(1)?, a.i(2)?)),
        "setAck" => j(store.set_ack(&a.s(0)?, &a.s(1)?, a.i(2)?)),
        "recordReceipt" => j(store.record_receipt(&a.s(0)?, &a.s(1)?, &a.s(2)?, &a.t(3)?)),
        "messageReceipts" => j(store.message_receipts(&a.s(0)?, &a.s(1)?)),
        "editMessage" => j(store.edit_message(&a.s(0)?, &a.s(1)?, &a.s(2)?, now)),
        "setAudioPreview" => {
            store.set_audio_preview(&a.s(0)?, &a.s(1)?, &a.s(2)?)?;
            Ok(Value::Null)
        }
        "raisePriority" => j(store.raise_priority(&a.s(0)?, &a.s(1)?)),
        "setReaction" => j(store.set_reaction(&a.s(0)?, &a.s(1)?, &a.s(2)?, &a.s(3)?, now)),
        "recordLabelExample" => {
            store.record_label_example(&a.s(0)?, &a.s(1)?, now)?;
            Ok(Value::Null)
        }
        "labelExamples" => j(store.label_examples(&a.s(0)?, a.oi(1).unwrap_or(10) as usize)),
        "setNote" => j(store.set_note(&a.s(0)?, a.os(1).as_deref())),
        // contatos, LID, fotos, mídia
        "savedName" => j(store.saved_name(&a.s(0)?)),
        "clearSavedName" => j(store.clear_saved_name(&a.s(0)?)),
        "pnForLid" => j(store.pn_for_lid(&a.s(0)?)),
        "mapLid" => j(store.map_lid(&a.s(0)?, &a.s(1)?)),
        "getPhoto" => j(store.get_photo(&a.s(0)?)),
        "setPhoto" => {
            store.set_photo(&a.s(0)?, a.os(1).as_deref(), now)?;
            Ok(Value::Null)
        }
        "forgetPhoto" => {
            store.forget_photo(&a.s(0)?)?;
            Ok(Value::Null)
        }
        "getMediaRef" => j(store.get_media_ref(&a.s(0)?, &a.s(1)?)),
        "updateMediaPath" => {
            store.update_media_path(&a.s(0)?, &a.s(1)?, &a.s(2)?, &a.s(3)?)?;
            Ok(Value::Null)
        }
        // rascunho e lembretes
        "setPendingDraft" => j(store.set_pending_draft(&a.s(0)?, &a.t(1)?, now)),
        "getPendingDraft" => j(store.get_pending_draft(&a.s(0)?)),
        "clearPendingDraft" => j(store.clear_pending_draft(&a.s(0)?)),
        "listReminders" => j(store.list_reminders(&a.s(0)?)),
        "addReminder" => j(store.add_reminder(&a.s(0)?, a.i(1)?, &a.s(2)?, now)),
        "finishReminder" => j(store.finish_reminder(a.i(0)?, &a.s(1)?, now)),
        "fireDueReminders" => j(store.fire_due_reminders(now)),
        "wakeSnoozed" => j(store.wake_snoozed(now)),
        // respostas rápidas, conta, etiquetas
        "saveQuickReplies" => j(store.save_quick_replies(&a.t::<Vec<QuickReplyIn>>(0)?)),
        "clearConversations" => {
            store.clear_conversations()?;
            Ok(Value::Null)
        }
        "switchAccount" => j(store.switch_account(&a.s(0)?)),
        "saveLabels" => j(store.save_labels(&a.t::<Vec<LabelInput>>(0)?)),
        "listWaLabels" => j(store.list_wa_labels()),
        "applyWaLabel" => j(store.apply_wa_label(&a.t(0)?, now)),
        "applyWaAssociation" => j(store.apply_wa_association(&a.s(0)?, &a.s(1)?, a.b(2))),
        "waLabelDiff" => j(store.wa_label_diff(&a.t(0)?, &a.t(1)?)),
        "importWaLabels" => j(store.import_wa_labels()),
        // IA, configurações, vigilância
        "recordAiUsage" => {
            store.record_ai_usage(&a.t(0)?)?;
            Ok(Value::Null)
        }
        "aiUsageSummary" => j(store.ai_usage_summary(a.oi(0), a.get(1).as_f64().unwrap_or(0.0), a.os(2).as_deref())),
        "listSettings" => j(store.list_settings()),
        "vigilanciaNivel" => j(store.vigilancia_nivel(&a.s(0)?)),
        "vigilanciaRegistrar" => {
            store.vigilancia_registrar(&a.s(0)?, &a.s(1)?, a.i(2)?, a.i(3)?)?;
            Ok(Value::Null)
        }
        "vigilanciaLimpar" => j(store.vigilancia_limpar(a.i(0)?)),
        "geocacheGet" => j(store.geocache_get(&a.s(0)?)),
        "geocacheSet" => {
            store.geocache_set(&a.s(0)?, a.t(1)?, a.i(2)?)?;
            Ok(Value::Null)
        }
        other => Err(anyhow!("método desconhecido: {other}")),
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (db, ops) = (args.next().ok_or_else(|| anyhow!("uso: ops <inbox.db> <ops.json>"))?, args.next().ok_or_else(|| anyhow!("falta ops.json"))?);
    let store = Store::open(&db)?;
    let ops: Vec<Value> = serde_json::from_slice(&std::fs::read(&ops)?)?;
    let mut done: Vec<Value> = Vec::with_capacity(ops.len());
    for op in &ops {
        let method = op["method"].as_str().unwrap_or("");
        let raw = op["args"].as_array().cloned().unwrap_or_default();
        let resolved: Vec<Value> = raw.iter().map(|v| resolve(v, &done)).collect();
        let out = run(&store, method, &Args(&resolved), op["now"].as_i64()).unwrap_or_else(|e| json!({ "__error": e.to_string() }));
        done.push(out);
    }
    println!("{}", serde_json::to_string(&done)?);
    Ok(())
}
