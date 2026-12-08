//! Tipos de entrada e de retorno das escritas do `Store`, com o mesmo JSON do Node (camelCase onde `server/db.ts` usa).

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::types::{Chat, Message, js_f64};

/// Distingue campo ausente (`None`, não mexe) de `null` explícito (`Some(None)`, grava NULL), como o `!== undefined` do TS.
pub fn double_option<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Ok(Some(Option::<T>::deserialize(d)?))
}

/// `f64` opcional como o JSON.stringify: inteiro sai sem ".0", ausente vira null.
pub fn js_opt_f64<S: serde::Serializer>(v: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(f) => js_f64(f, s),
        None => s.serialize_none(),
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChatHead {
    pub last_at: i64,
    pub status: String,
    pub archived: bool,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChatInit {
    pub status: Option<String>,
    pub unread: Option<i64>,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct NamesIn {
    pub saved: Option<String>,
    pub push: Option<String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChatPatch {
    pub status: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub label: Option<Option<String>>,
    pub extra_labels: Option<Vec<String>>,
    pub pinned: Option<bool>,
    pub archived: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub muted_until: Option<Option<i64>>,
    #[serde(default, deserialize_with = "double_option")]
    pub snoozed_until: Option<Option<i64>>,
    #[serde(default, deserialize_with = "double_option")]
    pub auto_transcribe: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub auto_translate: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub translate_lang: Option<Option<String>>,
    pub marked_unread: Option<bool>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Classification {
    pub label: String,
    pub confidence: f64,
    pub needs_reply: f64,
    pub urgent: f64,
    pub priority: Option<String>,
    pub reason: Option<String>,
}

/// Mensagem que chega do WhatsApp (ou enviada por mim); `media`, `quoted`, `extra` e `contacts` já vêm em JSON.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct IncomingMessage {
    pub chat_jid: String,
    pub id: String,
    pub from_me: bool,
    pub at: i64,
    pub text: String,
    pub kind: String,
    pub raw_jid: String,
    pub forwarded: Option<i64>,
    pub participant: Option<String>,
    pub media: Option<String>,
    pub quoted: Option<String>,
    pub extra: Option<String>,
    pub ack: Option<i64>,
    pub contacts: Option<String>,
    pub raw: Option<Vec<u8>>,
    pub silent: Option<bool>,
}

#[derive(Serialize, Clone, Debug)]
pub struct MessageAndChat {
    pub message: Message,
    pub chat: Chat,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ReadKey {
    pub id: String,
    pub raw_jid: String,
    pub participant: Option<String>,
}

/// O que o servidor precisa para citar ou apagar uma mensagem no WhatsApp.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MessageKeyRef {
    pub chat_jid: String,
    pub id: String,
    pub raw_jid: String,
    pub from_me: bool,
    pub participant: Option<String>,
    pub text: String,
    pub at: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct PollRef {
    #[serde(flatten)]
    pub key: MessageKeyRef,
    pub poll: Value,
}

#[derive(Serialize, Clone, Debug)]
pub struct StickerRef {
    #[serde(rename = "chatJid")]
    pub chat_jid: String,
    pub id: String,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MediaGroup {
    Visual,
    Docs,
    Links,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct MediaFilter {
    pub q: Option<String>,
    /// "me" ou "them".
    pub from: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct ExportMedia {
    #[serde(rename = "type")]
    pub kind: String,
    pub mimetype: String,
    #[serde(rename = "fileName")]
    pub file_name: Value,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExportRow {
    pub id: String,
    pub at: i64,
    pub from_me: bool,
    pub author: Option<String>,
    pub text: String,
    pub kind: String,
    pub media: Option<ExportMedia>,
    pub deleted: bool,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptIn {
    pub delivered_at: Option<i64>,
    pub read_at: Option<i64>,
    pub played_at: Option<i64>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub participant: String,
    pub name: String,
    pub delivered_at: Option<i64>,
    pub read_at: Option<i64>,
    pub played_at: Option<i64>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptResult {
    pub message: Message,
    pub read_count: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct LabelExample {
    pub label: String,
    pub snippet: String,
}

/// Etiqueta vinda da tela: `wa_id` ausente (`None`) reaproveita o elo atual; `null` (`Some(None)`) desliga.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LabelInput {
    pub name: String,
    pub description: String,
    #[serde(default, deserialize_with = "double_option")]
    pub wa_id: Option<Option<String>>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct QuickReplyIn {
    pub shortcut: String,
    pub text: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WaLabel {
    pub id: String,
    pub name: String,
    pub color: Option<i64>,
    pub deleted: bool,
    pub predefined_id: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WaLabelIn {
    pub id: String,
    pub name: String,
    pub color: Option<f64>,
    pub deleted: Option<bool>,
    /// Texto ou número (o celular manda os dois).
    pub predefined_id: Option<Value>,
}

/// Só o que `waLabelDiff` lê de uma conversa.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChatLabels {
    pub label: Option<String>,
    #[serde(default)]
    pub extra_labels: Vec<String>,
}

impl From<&Chat> for ChatLabels {
    fn from(c: &Chat) -> Self {
        Self { label: c.label.clone(), extra_labels: c.extra_labels.clone() }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct WaLabelDiff {
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct ImportWaLabels {
    pub created: i64,
    pub skipped: i64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PendingDraftMedia {
    pub body: Vec<u8>,
    pub mimetype: String,
    pub file_name: String,
}

impl<'de> Deserialize<'de> for PendingDraftMedia {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Raw {
            body: Vec<u8>,
            mimetype: String,
            file_name: String,
        }
        let r = Raw::deserialize(d)?;
        Ok(Self { body: r.body, mimetype: r.mimetype, file_name: r.file_name })
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PendingDraftIn {
    pub text: String,
    pub quoted_id: Option<String>,
    pub media: Option<PendingDraftMedia>,
    pub source: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PendingDraft {
    pub text: String,
    pub quoted_id: Option<String>,
    pub media: Option<PendingDraftMedia>,
    pub source: String,
    pub created_at: i64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Photo {
    pub file: Option<String>,
    pub fetched_at: i64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ReminderFired {
    pub reminder: crate::types::Reminder,
    pub chat: Chat,
}

#[derive(Deserialize, Clone, Copy, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_tokens: i64,
}

/// Uma chamada de IA registrada para o painel de gastos.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AiUsageRow {
    pub at: i64,
    pub provider: String,
    pub kind: String,
    pub chat_jid: Option<String>,
    pub model: String,
    pub usage: TokenUsage,
    pub cost_usd: f64,
    pub label: Option<String>,
    pub confidence: Option<f64>,
    pub needs_reply: Option<f64>,
    pub urgent: Option<f64>,
    pub ok: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UsageTotals {
    pub calls: i64,
    pub failures: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_tokens: i64,
    #[serde(serialize_with = "js_f64")]
    pub cost_usd: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UsageByKind {
    pub kind: String,
    pub calls: i64,
    pub tokens: i64,
    #[serde(serialize_with = "js_f64")]
    pub cost_usd: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UsageByProvider {
    pub provider: String,
    pub calls: i64,
    pub tokens: i64,
    #[serde(serialize_with = "js_f64")]
    pub cost_usd: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UsageByDay {
    pub day: String,
    pub calls: i64,
    #[serde(serialize_with = "js_f64")]
    pub cost_usd: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UsageByLabel {
    pub label: String,
    pub count: i64,
    #[serde(serialize_with = "js_f64")]
    pub avg_confidence: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UsageClassification {
    pub total: i64,
    pub failures: i64,
    #[serde(serialize_with = "js_opt_f64")]
    pub avg_confidence: Option<f64>,
    #[serde(serialize_with = "js_opt_f64")]
    pub needs_reply_share: Option<f64>,
    #[serde(serialize_with = "js_opt_f64")]
    pub urgent_share: Option<f64>,
    pub by_label: Vec<UsageByLabel>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UsageTopChat {
    pub jid: String,
    pub name: String,
    pub calls: i64,
    #[serde(serialize_with = "js_f64")]
    pub cost_usd: f64,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct UsageClaude {
    pub api_calls: i64,
    #[serde(serialize_with = "js_f64")]
    pub api_usd: f64,
    pub plan_calls: i64,
    pub plan_tokens: i64,
    #[serde(serialize_with = "js_f64")]
    pub plan_equiv_usd: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AiUsageSummary {
    pub since_at: Option<i64>,
    #[serde(serialize_with = "js_f64")]
    pub usd_brl: f64,
    pub provider: Option<String>,
    pub claude: UsageClaude,
    pub totals: UsageTotals,
    pub by_kind: Vec<UsageByKind>,
    pub by_provider: Vec<UsageByProvider>,
    pub by_day: Vec<UsageByDay>,
    pub classification: UsageClassification,
    pub top_chats: Vec<UsageTopChat>,
}
