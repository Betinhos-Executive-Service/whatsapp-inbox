//! Tipos que a interface recebe em JSON (mesmos nomes de campos e ordem de `server/db.ts`).

use serde::Serialize;
use serde_json::Value;

/// Número como o JSON.stringify do JavaScript: 1.0 sai "1".
pub fn js_f64<S: serde::Serializer>(v: &f64, s: S) -> Result<S::Ok, S::Error> {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 9.0e15 { s.serialize_i64(*v as i64) } else if v.is_finite() { s.serialize_f64(*v) } else { s.serialize_none() }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChatAi {
    pub label: String,
    #[serde(serialize_with = "js_f64")]
    pub confidence: f64,
    #[serde(serialize_with = "js_f64")]
    pub needs_reply: f64,
    #[serde(serialize_with = "js_f64")]
    pub urgent: f64,
    pub priority: Option<String>,
    pub reason: Option<String>,
    pub at: i64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AiUsageTotals {
    pub calls: i64,
    pub tokens: i64,
    #[serde(serialize_with = "js_f64")]
    pub cost_usd: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PinnedRef {
    pub id: String,
    pub until: i64,
    pub text: Option<String>,
    pub from_me: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PendingDraftSummary {
    pub text: String,
    pub has_media: bool,
    pub source: String,
    pub created_at: i64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    pub jid: String,
    pub name: String,
    pub phone: Option<String>,
    pub is_group: bool,
    pub saved: bool,
    pub last_at: i64,
    pub last_text: Option<String>,
    pub last_from_me: bool,
    pub unread: i64,
    pub status: String,
    pub label: Option<String>,
    pub label_source: Option<String>,
    pub ai: Option<ChatAi>,
    pub ai_error: Option<String>,
    pub note: Option<String>,
    pub reminder_at: Option<i64>,
    pub ai_usage: AiUsageTotals,
    pub extra_labels: Vec<String>,
    pub pinned_at: Option<i64>,
    pub archived: bool,
    pub muted_until: Option<i64>,
    pub snoozed_until: Option<i64>,
    pub auto_transcribe: Option<String>,
    pub auto_translate: Option<String>,
    pub translate_lang: Option<String>,
    pub marked_unread: bool,
    pub ephemeral: Option<i64>,
    pub pins: Vec<PinnedRef>,
    pub pending_draft: Option<PendingDraftSummary>,
    /// Trancada com código: só sai de `list_locked_chats` e das leituras por jid. Ausente no JSON quando falsa.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Reaction {
    pub emoji: String,
    pub from_me: bool,
    pub name: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PollOption {
    pub name: String,
    pub count: i64,
    pub mine: bool,
    pub voters: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct PollResult {
    pub options: Vec<PollOption>,
    pub voters: i64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct QuotedRef {
    pub id: String,
    pub text: String,
    pub from_me: bool,
    pub author: Value,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Original {
    pub text: String,
    pub kind: String,
    pub media: Option<Value>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub chat_jid: String,
    pub id: String,
    pub from_me: bool,
    pub at: i64,
    pub text: String,
    pub kind: String,
    pub media: Option<Value>,
    pub quoted: Option<QuotedRef>,
    pub deleted: bool,
    pub sender: Option<String>,
    pub ack: Option<i64>,
    pub edited_at: Option<i64>,
    pub reactions: Vec<Reaction>,
    pub contacts: Option<Value>,
    pub extra: Option<Value>,
    pub poll: Option<PollResult>,
    pub starred: bool,
    pub forwarded: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original: Option<Original>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub chat_jid: String,
    pub id: String,
    pub at: i64,
    pub from_me: bool,
    pub snippet: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Contact {
    pub jid: String,
    pub name: String,
    pub phone: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    pub name: String,
    pub description: String,
    pub wa_id: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct QuickReply {
    pub shortcut: String,
    pub text: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub id: i64,
    pub chat_jid: String,
    pub due_at: i64,
    pub text: String,
    pub fired_at: Option<i64>,
}

/// Uma linha do histórico de ligações (`GET /api/calls/history`).
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CallHistoryItem {
    pub chat_jid: String,
    /// Id da mensagem da ligação na conversa.
    pub id: String,
    pub at: i64,
    pub name: String,
    pub is_group: bool,
    /// `in` | `out`.
    pub direction: &'static str,
    /// Recebida e não atendida.
    pub missed: bool,
    /// `missed`, `rejected`, `connected`…; `None` em registro antigo.
    pub outcome: Option<String>,
    pub video: bool,
    pub seconds: Option<i64>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct CallHistoryPage {
    pub items: Vec<CallHistoryItem>,
    /// Cursor da próxima página; `None` no fim.
    pub next: Option<String>,
}
