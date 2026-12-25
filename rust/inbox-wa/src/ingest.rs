//! Ingestão: mensagem do WhatsApp → `IncomingMessage` e escritas no Store (porte de `ingest`,
//! `ingestContent`, `ingestStub`, `onCall`, votos, fixadas, temporárias e histórico do whatsapp.ts).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use anyhow::Result;
use base64::Engine;
use inbox_core::Store;
use inbox_core::inputs::{ChatHead, ChatInit, ChatPatch, IncomingMessage, NamesIn};
use inbox_core::types::QuotedRef;
use inbox_core::store::WAITING_TEXT;
use inbox_core::wa::{MessageEvent, RemoveEvent, WaEvent};
use serde_json::Value;
use tokio::sync::broadcast;
use whatsapp_rust::waproto::prelude::ProtoMessage;
use whatsapp_rust::waproto::whatsapp as wa;

use crate::contacts::extract_contacts;
use crate::history::{arrival_at, chronological, is_live_arrival};
use crate::jid::{is_conversation, is_group, is_lid, is_pn, join_names, normalized, user};
use crate::poll::{decrypt_vote, options_from_hashes};
use crate::text::{
    Action, CallInfo, CallOutcome, Extra, PinAction, call_text, ephemeral_change, ephemeral_label, extract_action, extract_context, extract_extra,
    extract_media, extract_pin, extract_text, normalize, revoked_id, view_once_label, view_once_text, view_once_wrapper, album_parent_id,
};

/// Janela do "ao vivo": chegou há menos de 2 min.
pub const LIVE_WINDOW_MS: i64 = 2 * 60 * 1000;
/// "Silenciar sempre" no app: a maior data possível (a mesma da tela).
pub const MUTE_FOREVER: i64 = 8_640_000_000_000_000;
/// Metadados de grupo valem 5 min.
pub const GROUP_TTL_MS: u128 = 5 * 60_000;

/// Avisos de grupo (messageStubType) que aparecem na conversa.
pub mod stub {
    pub const CIPHERTEXT: i32 = 2;
    pub const CREATE: i32 = 20;
    pub const SUBJECT: i32 = 21;
    pub const ICON: i32 = 22;
    pub const DESCRIPTION: i32 = 24;
    pub const RESTRICT: i32 = 25;
    pub const ANNOUNCE: i32 = 26;
    pub const ADD: i32 = 27;
    pub const REMOVE: i32 = 28;
    pub const PROMOTE: i32 = 29;
    pub const DEMOTE: i32 = 30;
    pub const INVITE: i32 = 31;
    pub const LEAVE: i32 = 32;
    pub const MISSED_VOICE: i32 = 40;
    pub const MISSED_VIDEO: i32 = 41;
    pub const MISSED_GROUP_VOICE: i32 = 45;
    pub const MISSED_GROUP_VIDEO: i32 = 46;
    pub const JOIN_REQUEST: i32 = 71;
    pub const EPHEMERAL: i32 = 72;
}

/// Status de entrega do WebMessageInfo (PENDING = 1, SERVER_ACK = 2, READ = 4).
pub const PENDING: i64 = 1;
pub const SERVER_ACK: i64 = 2;
pub const READ: i64 = 4;

pub use inbox_core::js::now_ms;

/// Fim do silêncio vindo do celular: 0 = não silenciada; negativo = sempre.
pub fn muted_until_of(end: i64) -> Option<i64> {
    if end == 0 { None } else if end < 0 { Some(MUTE_FOREVER) } else { Some(end) }
}

/// Mensagem no formato do `WAMessage` do Baileys: o que a ingestão lê, venha do socket, do histórico ou de um aviso.
#[derive(Default)]
pub struct WaMsg<'a> {
    pub remote_jid: String,
    pub remote_jid_alt: Option<String>,
    pub from_me: bool,
    pub id: String,
    pub participant: Option<String>,
    pub participant_alt: Option<String>,
    pub message: Option<&'a wa::Message>,
    pub push_name: Option<&'a str>,
    /// Segundos desde a época (0 = agora).
    pub timestamp: i64,
    pub status: Option<i64>,
    pub stub_type: Option<i32>,
    pub stub_params: Vec<String>,
    /// Visualização única que chegou sem conteúdo.
    pub view_once_empty: bool,
}

impl<'a> WaMsg<'a> {
    /// Do histórico do celular; `alt` é o par número/LID que a conversa traz.
    pub fn from_web(w: &'a wa::WebMessageInfo, alt: Option<&str>) -> Option<Self> {
        let key = w.key.as_option()?;
        Some(WaMsg {
            remote_jid: key.remote_jid.clone()?,
            remote_jid_alt: alt.map(str::to_owned),
            from_me: key.from_me == Some(true),
            id: key.id.clone()?,
            participant: key.participant.clone().or_else(|| w.participant.clone()),
            participant_alt: None,
            message: w.message.as_option(),
            push_name: w.push_name.as_deref(),
            timestamp: w.message_timestamp.unwrap_or(0) as i64,
            status: w.status.map(|s| s as i64),
            stub_type: w.message_stub_type.map(|s| s as i32),
            stub_params: w.message_stub_parameters.clone(),
            view_once_empty: false,
        })
    }
}

/// Ligação em andamento (o WhatsApp avisa oferta, atendimento e fim em eventos separados).
pub struct CallState {
    pub chat_jid: String,
    pub id: String,
    pub video: bool,
    pub group: bool,
    pub accepted_at: Option<i64>,
    /// Chamada feita por este app: o registro sai como mensagem minha e "não atendida" não conta como não lida.
    pub outgoing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallStatus {
    Offer,
    Accept,
    Reject,
    Timeout,
    Terminate,
}

/// Evento de ligação no formato do `WACallEvent` do Baileys.
pub struct CallEv {
    pub id: String,
    pub from: String,
    pub caller_pn: Option<String>,
    pub group_jid: Option<String>,
    pub is_group: bool,
    pub is_video: bool,
    pub offline: bool,
    pub at_secs: Option<i64>,
    pub status: CallStatus,
}

/// Estado compartilhado pela ingestão e pelo cliente.
pub struct Core {
    pub store: Arc<Store>,
    pub events: broadcast::Sender<WaEvent>,
    /// Meu número e meu LID, normalizados.
    pub me: RwLock<(Option<String>, Option<String>)>,
    pub offline_batch: AtomicBool,
    pub calls: Mutex<HashMap<String, CallState>>,
    pub groups: Mutex<HashMap<String, (Instant, Arc<whatsapp_rust::GroupMetadata>)>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Core {
    pub fn new(store: Arc<Store>, events: broadcast::Sender<WaEvent>) -> Self {
        Core { store, events, me: RwLock::new((None, None)), offline_batch: AtomicBool::new(false), calls: Mutex::default(), groups: Mutex::default() }
    }

    pub fn emit(&self, ev: WaEvent) {
        let _ = self.events.send(ev);
    }

    pub fn diag(&self, line: impl Into<String>) {
        let line = line.into();
        eprintln!("[whatsapp] {line}");
        self.emit(WaEvent::Diag(line));
    }

    pub fn forget_group(&self, jid: &str) {
        lock(&self.groups).remove(jid);
    }

    pub fn calls(&self) -> std::sync::MutexGuard<'_, HashMap<String, CallState>> {
        lock(&self.calls)
    }

    pub fn set_me(&self, pn: Option<String>, lid: Option<String>) {
        *self.me.write().unwrap_or_else(|e| e.into_inner()) = (pn.map(|j| normalized(&j)), lid.map(|j| normalized(&j)));
    }

    /// Formas do meu JID (número e LID).
    pub fn me_jids(&self) -> Vec<String> {
        let me = self.me.read().unwrap_or_else(|e| e.into_inner());
        me.0.iter().chain(me.1.iter()).cloned().collect()
    }

    /// O JID (número ou LID) é deste aparelho?
    pub fn is_me(&self, jid: Option<&str>) -> bool {
        let Some(jid) = jid else { return false };
        let me = self.me.read().unwrap_or_else(|e| e.into_inner());
        if me.0.is_none() {
            return false;
        }
        let n = normalized(jid);
        me.0.as_deref() == Some(&n) || me.1.as_deref() == Some(&n)
    }

    fn chat_of(&self, jid: &str) -> Result<inbox_core::types::Chat> {
        self.store.get_chat(jid)?.ok_or_else(|| anyhow::anyhow!("conversa {jid} sumiu"))
    }

    fn emit_update(&self, chat_jid: &str, message: inbox_core::types::Message) -> Result<()> {
        let chat = self.chat_of(chat_jid)?;
        self.emit(WaEvent::Update(Box::new(inbox_core::inputs::MessageAndChat { message, chat })));
        Ok(())
    }

    /// JID da conversa: número quando conhecido, senão o LID.
    pub fn canonical(&self, raw: &str, alt: Option<&str>) -> Result<String> {
        if is_group(raw) {
            return Ok(raw.to_owned());
        }
        if is_pn(raw) {
            return Ok(normalized(raw));
        }
        if let Some(alt) = alt.filter(|a| is_pn(a)) {
            let pn = normalized(alt);
            self.learn_lid(&normalized(raw), &pn)?;
            return Ok(pn);
        }
        let lid = normalized(raw);
        Ok(self.store.pn_for_lid(&lid)?.unwrap_or(lid))
    }

    pub fn learn_lid(&self, lid: &str, pn: &str) -> Result<()> {
        if !is_lid(lid) || !is_pn(pn) || self.store.pn_for_lid(lid)?.as_deref() == Some(pn) {
            return Ok(());
        }
        if let Some(merged) = self.store.map_lid(lid, pn)? {
            // Trancada, a conversa que a tela listava pelo LID (ou pelo número) some sem evento próprio.
            let locked = merged.locked;
            self.emit(WaEvent::Chat(Box::new(merged)));
            if locked {
                self.emit(WaEvent::Reload);
            }
        }
        Ok(())
    }

    /// O contato trocou de número: trancado no antigo, trancado no novo, mesmo sem o LID que liga os dois.
    pub fn number_changed(&self, old: &str, new: &str, lid: Option<&str>) -> Result<()> {
        if self.store.is_locked(old)? && !self.store.is_locked(new)? {
            self.store.set_locked(new, true)?;
            self.emit(WaEvent::Reload);
        }
        lid.map_or(Ok(()), |lid| self.learn_lid(lid, new))
    }

    /// Outro número no QR = outra caixa de entrada: as conversas do número anterior saem.
    pub fn check_account(&self, me: Option<&str>) -> Result<()> {
        let Some(me) = me.filter(|m| is_pn(m)) else { return Ok(()) };
        if self.store.switch_account(user(me))? {
            self.emit(WaEvent::Reload);
        }
        Ok(())
    }

    /// Nome de um participante: agenda/perfil, depois número; None se desconhecido.
    pub fn name_of(&self, raw: &str, alt: Option<&str>) -> Result<Option<String>> {
        if self.is_me(Some(raw)) {
            return Ok(Some("Você".into()));
        }
        let jid = self.canonical(raw, alt)?;
        Ok(match self.store.contact_name(&jid)? {
            Some(n) => Some(n),
            None if is_pn(&jid) => Some(format!("+{}", user(&jid))),
            None => None,
        })
    }

    /// "@5511…" ou "@<lid>" no texto viram "@Nome" quando o contato é conhecido.
    fn resolve_mentions(&self, text: &str, mentions: &[String]) -> Result<String> {
        let mut out = text.to_owned();
        for jid in mentions {
            let u = user(jid);
            if u.is_empty() {
                continue;
            }
            if let Some(name) = self.name_of(jid, None)? {
                out = out.replace(&format!("@{u}"), &format!("@{}", name.strip_prefix('+').unwrap_or(&name)));
            }
        }
        Ok(out)
    }

    fn quote_ref(&self, chat_jid: &str, id: &str, participant: Option<&str>, text: &str, group: bool) -> Result<QuotedRef> {
        let saved = self.store.get_message(chat_jid, id)?;
        let from_me = saved.map(|m| m.from_me).unwrap_or_else(|| self.is_me(participant));
        let author = match participant {
            Some(p) if !from_me && group => self.name_of(p, None)?.map(Value::String).unwrap_or(Value::Null),
            _ => Value::Null,
        };
        Ok(QuotedRef { id: id.to_owned(), text: text.to_owned(), from_me, author })
    }

    fn arrival(&self, chat_jid: &str, at: i64, live: bool) -> Result<(bool, Option<ChatHead>)> {
        let before = self.store.chat_head(chat_jid)?;
        let last = before.as_ref().map(|b| b.last_at);
        Ok((is_live_arrival(live, at, last, LIVE_WINDOW_MS, now_ms()), before))
    }

    fn timestamp(m: &WaMsg) -> i64 {
        arrival_at(m.timestamp, now_ms())
    }

    /// Lote: a que falhar fica no log e não leva as demais junto. Devolve quantas falharam.
    pub fn ingest_all(&self, list: &[WaMsg], live: bool, quiet: bool, offline: bool) -> usize {
        let mut failed = 0;
        self.offline_batch.store(offline, Ordering::Relaxed);
        for m in list {
            if let Err(e) = self.ingest(m, live, quiet) {
                failed += 1;
                self.diag(format!("mensagem {} de {} não foi gravada: {e:#}", m.id, m.remote_jid));
            }
        }
        self.offline_batch.store(false, Ordering::Relaxed);
        failed
    }

    /// `quiet`: lote do histórico; a tela recarrega uma vez no fim, sem um evento por mensagem.
    pub fn ingest(&self, m: &WaMsg, live: bool, quiet: bool) -> Result<()> {
        let raw = m.remote_jid.as_str();
        let wrapped = view_once_wrapper(m.message);
        let view_once = (m.view_once_empty && m.message.is_none()) || wrapped.is_some();
        if !is_conversation(raw) || m.id.is_empty() {
            return Ok(());
        }
        let chat_jid = self.canonical(raw, m.remote_jid_alt.as_deref())?;
        if m.message.is_none() && !view_once {
            if m.stub_type == Some(stub::CIPHERTEXT) {
                let why = m.stub_params.first().map(String::as_str).unwrap_or("sem motivo");
                self.diag(format!("mensagem {} de {chat_jid} não decifrou ({why}); aguardando reenvio", m.id));
                if !quiet {
                    self.add_notice(&chat_jid, m, WAITING_TEXT, live, quiet, "system", None, false)?;
                }
                return Ok(());
            }
            if m.stub_type.is_some_and(|t| t != 0) {
                self.ingest_stub(m, &chat_jid, live, quiet)?;
            }
            return Ok(());
        }
        self.ingest_content(m, raw, &chat_jid, wrapped, view_once, live, quiet)?;
        if self.store.drop_waiting(&chat_jid, &m.id)? && !quiet {
            let chat = self.chat_of(&chat_jid)?;
            self.emit(WaEvent::Remove(Box::new(RemoveEvent { chat_jid, id: m.id.clone(), chat })));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn ingest_content(&self, m: &WaMsg, raw: &str, chat_jid: &str, wrapped: Option<&'static str>, view_once: bool, live: bool, quiet: bool) -> Result<()> {
        let empty = wa::Message::default();
        let content = m.message.and_then(normalize).unwrap_or(&empty);
        if let Some(revoked) = revoked_id(content) {
            if let Some(message) = self.store.mark_revoked(chat_jid, revoked, None)?
                && !quiet
            {
                self.emit_update(chat_jid, message)?;
            }
            return Ok(());
        }
        if let Some(action) = extract_action(content) {
            return self.apply_action(chat_jid, action, m, quiet);
        }
        if let Some(pin) = extract_pin(content, m.message) {
            return self.apply_pin(chat_jid, pin, m, live, quiet);
        }
        if let Some(update) = content.poll_update_message.as_option() {
            return self.apply_vote(chat_jid, update, m, quiet);
        }
        if let Some(seconds) = ephemeral_change(content) {
            return self.apply_ephemeral(chat_jid, seconds, m, live, quiet);
        }
        let extracted = if view_once { Some(view_once_text(wrapped.and_then(view_once_label), m.from_me)) } else { extract_text(content) };
        let mut media = if view_once { None } else { extract_media(content) };
        if let Some(media) = media.as_mut() {
            media.album = album_parent_id(content, m.message);
        }
        let Some(mut extracted) = extracted else { return Ok(()) };
        let at = Self::timestamp(m);
        let group = is_group(raw);
        let secret = m.message.and_then(|x| x.message_context_info.as_option()).and_then(|i| i.message_secret.as_deref());
        let mut extra = if view_once { None } else { extract_extra(content, secret) };
        if let Some(Extra::Call(call)) = extra.as_mut() {
            if self.store.has_call_near(chat_jid, at, None)? {
                return Ok(());
            }
            call.outgoing = m.from_me;
            extracted.text = call_text(call);
        }
        let author = if group && !m.from_me { Some(self.author_name(m)?) } else { None };
        let ctx = extract_context(content);
        let body = if ctx.mentions.is_empty() { extracted.text } else { self.resolve_mentions(&extracted.text, &ctx.mentions)? };
        let quoted = match &ctx.quoted {
            Some(q) => Some(serde_json::to_string(&self.quote_ref(chat_jid, &q.id, q.participant.as_deref(), &q.text, group)?)?),
            None => None,
        };
        let contacts = if view_once { None } else { extract_contacts(content).map(|l| serde_json::to_string(&l)).transpose()? };
        let mut incoming = IncomingMessage {
            chat_jid: chat_jid.to_owned(),
            id: m.id.clone(),
            raw_jid: raw.to_owned(),
            participant: if group { m.participant.clone() } else { None },
            from_me: m.from_me,
            at,
            text: match author {
                Some(a) => format!("{a}: {body}"),
                None => body,
            },
            kind: extracted.kind.into_owned(),
            media: media.map(|x| serde_json::to_string(&x)).transpose()?,
            contacts,
            quoted,
            extra: extra.map(|e| e.to_json()),
            ack: if m.from_me { m.status } else { None },
            forwarded: Some(ctx.forwarded),
            raw: None,
            silent: None,
        };
        let (is_live, before) = self.arrival(chat_jid, at, live)?;
        // Enviada agora: guarda o proto (o `getMessage` do Baileys; aqui serve de registro do que saiu).
        if is_live && m.from_me
            && let Some(msg) = m.message
        {
            incoming.raw = Some(msg.encode_to_vec());
        }
        let push = (!group && !m.from_me).then_some(m.push_name).flatten().filter(|p| !p.is_empty());
        if self.store.fill_waiting(&incoming)? {
            self.diag(format!("mensagem {} de {chat_jid} chegou no reenvio", m.id));
            if let Some(p) = push {
                self.store.set_names(chat_jid, &NamesIn { saved: None, push: Some(p.to_owned()) })?;
            }
            if quiet {
                return Ok(());
            }
            let message = self.store.get_message(chat_jid, &m.id)?.ok_or_else(|| anyhow::anyhow!("mensagem {} sumiu", m.id))?;
            let chat = self.chat_of(chat_jid)?;
            self.emit(WaEvent::Update(Box::new(inbox_core::inputs::MessageAndChat { message: message.clone(), chat: chat.clone() })));
            let offline = self.offline_batch.load(Ordering::Relaxed);
            self.emit(WaEvent::Message(Box::new(MessageEvent { message, chat, live: is_live, offline, filled: true, before })));
            return Ok(());
        }
        if quiet {
            self.store.insert_message(&incoming, is_live)?;
            if let Some(p) = push {
                self.store.set_names(chat_jid, &NamesIn { saved: None, push: Some(p.to_owned()) })?;
            }
            return Ok(());
        }
        if let Some(p) = push {
            self.store.set_names(chat_jid, &NamesIn { saved: None, push: Some(p.to_owned()) })?;
        }
        if let Some(r) = self.store.add_message(&incoming, is_live)? {
            let offline = self.offline_batch.load(Ordering::Relaxed);
            self.emit(WaEvent::Message(Box::new(MessageEvent { message: r.message, chat: r.chat, live: is_live, offline, filled: false, before })));
        }
        Ok(())
    }

    /// Aviso na conversa; só ligação perdida e mensagem aguardando contam como não lida.
    #[allow(clippy::too_many_arguments)]
    pub fn add_notice(&self, chat_jid: &str, m: &WaMsg, text: &str, live: bool, quiet: bool, kind: &str, extra: Option<String>, silent: bool) -> Result<()> {
        let at = Self::timestamp(m);
        let incoming = IncomingMessage {
            chat_jid: chat_jid.to_owned(),
            id: m.id.clone(),
            raw_jid: m.remote_jid.clone(),
            participant: if is_group(&m.remote_jid) { m.participant.clone() } else { None },
            from_me: m.from_me,
            at,
            text: text.to_owned(),
            kind: kind.to_owned(),
            extra,
            silent: Some(silent),
            forwarded: None,
            media: None,
            quoted: None,
            ack: None,
            contacts: None,
            raw: None,
        };
        let (is_live, before) = self.arrival(chat_jid, at, live)?;
        if quiet {
            self.store.insert_message(&incoming, is_live)?;
            return Ok(());
        }
        if let Some(r) = self.store.add_message(&incoming, is_live)? {
            let offline = self.offline_batch.load(Ordering::Relaxed);
            self.emit(WaEvent::Message(Box::new(MessageEvent { message: r.message, chat: r.chat, live: is_live && kind == "call", offline, filled: false, before })));
        }
        Ok(())
    }

    /// Quem fez a ação: "Você", o autor no grupo ou o contato.
    fn actor_name(&self, chat_jid: &str, m: &WaMsg) -> Result<String> {
        if m.from_me {
            return Ok("Você".into());
        }
        if is_group(&m.remote_jid) {
            return Ok(match &m.participant {
                Some(p) => self.name_of(p, m.participant_alt.as_deref())?.or_else(|| m.push_name.map(str::to_owned)).unwrap_or_else(|| "Alguém".into()),
                None => "Alguém".into(),
            });
        }
        let name = self.store.get_chat(chat_jid)?.map(|c| c.name);
        Ok(name.or_else(|| m.push_name.map(str::to_owned)).unwrap_or_else(|| "O contato".into()))
    }

    fn apply_pin(&self, chat_jid: &str, pin: PinAction, m: &WaMsg, live: bool, quiet: bool) -> Result<()> {
        let at = Self::timestamp(m);
        let chat = self.store.set_pin(chat_jid, &pin.id, pin.pin.then(|| at + pin.seconds * 1000), Some(at))?;
        if pin.pin {
            let text = format!("{} fixou uma mensagem", self.actor_name(chat_jid, m)?);
            self.add_notice(chat_jid, m, &text, live, quiet, "system", None, true)?;
        }
        if let Some(chat) = chat
            && !quiet
        {
            self.emit(WaEvent::Chat(Box::new(chat)));
        }
        Ok(())
    }

    fn apply_ephemeral(&self, chat_jid: &str, seconds: i64, m: &WaMsg, live: bool, quiet: bool) -> Result<()> {
        let chat = self.store.set_ephemeral(chat_jid, (seconds != 0).then_some(seconds))?;
        let who = self.actor_name(chat_jid, m)?;
        let text = ephemeral_text(&who, seconds);
        self.add_notice(chat_jid, m, &text, live, quiet, "system", None, true)?;
        if let Some(chat) = chat
            && !quiet
        {
            self.emit(WaEvent::Chat(Box::new(chat)));
        }
        Ok(())
    }

    /// Um JID e o seu par (número ↔ LID), quando conhecido.
    pub fn with_alt<'s>(&self, jids: impl IntoIterator<Item = Option<&'s str>>) -> Result<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for raw in jids.into_iter().flatten() {
            let jid = normalized(raw);
            let alt = if is_lid(&jid) { self.store.pn_for_lid(&jid)? } else if is_pn(&jid) { self.store.lid_for_pn(&jid)? } else { None };
            for j in std::iter::once(jid).chain(alt) {
                if !out.contains(&j) {
                    out.push(j);
                }
            }
        }
        Ok(out)
    }

    /// Voto que chegou (de alguém ou meu, pelo celular): decifra e soma na enquete.
    fn apply_vote(&self, chat_jid: &str, update: &wa::message::PollUpdateMessage, m: &WaMsg, quiet: bool) -> Result<()> {
        let Some(poll_id) = update.poll_creation_message_key.as_option().and_then(|k| k.id.as_deref()) else { return Ok(()) };
        let Some(enc) = update.vote.as_option() else { return Ok(()) };
        let (Some(payload), Some(iv)) = (enc.enc_payload.as_deref(), enc.enc_iv.as_deref()) else { return Ok(()) };
        let poll_chat = if self.store.poll_ref(chat_jid, poll_id)?.is_some() { Some(chat_jid.to_owned()) } else { self.store.poll_chat(poll_id)? };
        let reference = match &poll_chat {
            Some(c) => self.store.poll_ref(c, poll_id)?,
            None => None,
        };
        let secret = reference.as_ref().and_then(|r| r.poll.get("secret")).and_then(Value::as_str).map(str::to_owned);
        let (Some(reference), Some(secret), Some(poll_chat)) = (reference, secret, poll_chat) else {
            eprintln!("Voto de enquete {poll_id} sem a enquete salva (conversa {chat_jid}).");
            return Ok(());
        };
        let secret = base64::engine::general_purpose::STANDARD.decode(secret)?;
        let group = is_group(&m.remote_jid);
        let mine = self.me_jids();
        let creators = if reference.key.from_me {
            self.with_alt(mine.iter().map(|s| Some(s.as_str())))?
        } else {
            self.with_alt([Some(reference.key.participant.as_deref().unwrap_or(&reference.key.raw_jid))])?
        };
        let voters = if m.from_me {
            self.with_alt(mine.iter().map(|s| Some(s.as_str())))?
        } else if group {
            self.with_alt([m.participant.as_deref(), m.participant_alt.as_deref()])?
        } else {
            self.with_alt([Some(m.remote_jid.as_str()), m.remote_jid_alt.as_deref(), Some(poll_chat.as_str())])?
        };
        let Some(got) = decrypt_vote(payload, iv, &secret, poll_id, &creators, &voters) else {
            eprintln!("Voto da enquete {poll_id} não decifrou (criador {}, votante {}).", creators.join("|"), voters.join("|"));
            return Ok(());
        };
        if !quiet {
            eprintln!("Voto da enquete {poll_id} decifrado com criador {} e votante {}.", got.creator, got.voter);
        }
        let used = if m.from_me { Some(&got.voter) } else if reference.key.from_me { Some(&got.creator) } else { None };
        if let Some(used) = used {
            self.remember_poll_addressing(&poll_chat, is_lid(used))?;
        }
        let voter = if m.from_me {
            "me".to_owned()
        } else if group {
            self.canonical(m.participant.as_deref().unwrap_or_default(), m.participant_alt.as_deref())?
        } else {
            self.canonical(&m.remote_jid, m.remote_jid_alt.as_deref())?
        };
        let options: Vec<String> = reference.poll.get("options").and_then(Value::as_array).map(|a| a.iter().filter_map(|o| o.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        let chosen = options_from_hashes(&options, &got.hashes);
        if let Some(message) = self.store.record_vote(&poll_chat, poll_id, &voter, &chosen, Some(Self::timestamp(m)))?
            && !quiet
        {
            self.emit_update(&poll_chat, message)?;
        }
        Ok(())
    }

    /// Guarda se a conversa endereça enquetes pelo LID (por conversa e como padrão geral).
    pub fn remember_poll_addressing(&self, chat_jid: &str, lid: bool) -> Result<()> {
        let v = if lid { "1" } else { "0" };
        self.store.set_setting(&format!("poll_lid:{chat_jid}"), Some(v))?;
        self.store.set_setting("poll_lid", Some(v))?;
        Ok(())
    }

    /// Participantes citados num aviso de grupo (JSON com id/LID e número, ou o JID puro).
    fn stub_people(&self, m: &WaMsg) -> Result<Vec<String>> {
        let mut out = Vec::with_capacity(m.stub_params.len());
        for p in &m.stub_params {
            let name = match serde_json::from_str::<Value>(p) {
                Ok(o) if o.is_object() => {
                    let get = |k: &str| o.get(k).and_then(Value::as_str);
                    match get("id").or_else(|| get("lid")).or_else(|| get("phoneNumber")) {
                        Some(raw) => self.name_of(raw, get("phoneNumber"))?,
                        None => None,
                    }
                }
                _ if p.contains('@') => self.name_of(p, None)?,
                _ => None,
            };
            out.push(name.unwrap_or_else(|| "alguém".into()));
        }
        Ok(out)
    }

    fn ingest_stub(&self, m: &WaMsg, chat_jid: &str, live: bool, quiet: bool) -> Result<()> {
        use stub::*;
        let t = m.stub_type.unwrap_or(0);
        let param = m.stub_params.first().map(String::as_str);
        if matches!(t, MISSED_VOICE | MISSED_VIDEO | MISSED_GROUP_VOICE | MISSED_GROUP_VIDEO) {
            if self.store.has_call_near(chat_jid, Self::timestamp(m), None)? {
                return Ok(());
            }
            let call = CallInfo { video: t == MISSED_VIDEO || t == MISSED_GROUP_VIDEO, group: t >= MISSED_GROUP_VOICE, outcome: CallOutcome::Missed, seconds: None, outgoing: false };
            return self.add_notice(chat_jid, m, &call_text(&call), live, quiet, "call", Some(Extra::Call(call).to_json()), false);
        }
        if t == EPHEMERAL {
            let seconds = param.and_then(|p| p.parse::<i64>().ok()).unwrap_or(0);
            if let Some(chat) = self.store.set_ephemeral(chat_jid, (seconds != 0).then_some(seconds))?
                && !quiet
            {
                self.emit(WaEvent::Chat(Box::new(chat)));
            }
        }
        if (ADD..=LEAVE).contains(&t) {
            self.forget_group(&m.remote_jid);
        }
        if t == ICON {
            self.store.forget_photo(chat_jid)?;
        }
        let who = self.actor_name(chat_jid, m)?;
        let on = matches!(param, Some("on" | "true"));
        let plural = |n: &[String]| n.len() > 1;
        let text = match t {
            CREATE => Some(match param.filter(|p| !p.is_empty()) {
                Some(p) => format!("{who} criou o grupo “{p}”"),
                None => format!("{who} criou o grupo"),
            }),
            SUBJECT => Some(format!("{who} mudou o nome do grupo para “{}”", param.unwrap_or(""))),
            ICON => Some(format!("{who} mudou a foto do grupo")),
            DESCRIPTION => Some(format!("{who} mudou a descrição do grupo")),
            RESTRICT => Some(if on { format!("{who} deixou só admins editarem os dados do grupo") } else { format!("{who} deixou todos editarem os dados do grupo") }),
            ANNOUNCE => Some(if on { format!("{who} deixou só admins enviarem mensagens") } else { format!("{who} deixou todos enviarem mensagens") }),
            ADD => {
                let names = self.stub_people(m)?;
                Some(if names.len() == 1 && names[0] == who { format!("{who} entrou no grupo") } else { format!("{who} adicionou {}", join_names(&names)) })
            }
            REMOVE => Some(format!("{who} removeu {}", join_names(&self.stub_people(m)?))),
            PROMOTE => {
                let n = self.stub_people(m)?;
                Some(format!("{} {}", join_names(&n), if plural(&n) { "agora são admins" } else { "agora é admin" }))
            }
            DEMOTE => {
                let n = self.stub_people(m)?;
                Some(format!("{} {}", join_names(&n), if plural(&n) { "não são mais admins" } else { "não é mais admin" }))
            }
            INVITE => Some(format!("{} entrou usando o link de convite", join_names(&self.stub_people(m)?))),
            LEAVE => Some(format!("{} saiu", join_names(&self.stub_people(m)?))),
            JOIN_REQUEST => Some(format!("{} entrou no grupo", join_names(&self.stub_people(m)?))),
            EPHEMERAL => Some(ephemeral_text(&who, param.and_then(|p| p.parse::<i64>().ok()).unwrap_or(0))),
            _ => None,
        };
        if let Some(text) = text {
            self.add_notice(chat_jid, m, &text, live, quiet, "system", None, true)?;
        }
        Ok(())
    }

    /// Chamada feita por este app: o fim dela passa por `on_call` como as recebidas.
    pub fn dial_call(&self, id: &str, chat_jid: &str, video: bool) {
        let state = CallState { chat_jid: chat_jid.to_owned(), id: format!("call-{id}"), video, group: false, accepted_at: None, outgoing: true };
        self.calls().insert(id.to_owned(), state);
    }

    /// Ligação: aparece na conversa na hora ("atenda no celular") e vira perdida, recusada ou atendida no fim.
    pub fn on_call(&self, c: &CallEv) -> Result<()> {
        let from = match (&c.group_jid, c.is_group) {
            (Some(g), true) => g.as_str(),
            _ => c.from.as_str(),
        };
        if !is_conversation(from) {
            return Ok(());
        }
        let (known_chat, known_video, known_group, accepted_at, known, outgoing) = {
            let calls = self.calls();
            match calls.get(&c.id) {
                Some(k) => (Some(k.chat_jid.clone()), Some(k.video), Some(k.group), k.accepted_at, true, k.outgoing),
                None => (None, None, None, None, false, false),
            }
        };
        let chat_jid = match known_chat {
            Some(j) => j,
            None => self.canonical(from, c.caller_pn.as_deref())?,
        };
        let id = format!("call-{}", c.id);
        let at = arrival_at(c.at_secs.unwrap_or(0), now_ms());
        let info = |outcome: CallOutcome, seconds: Option<i64>| CallInfo {
            video: known_video.unwrap_or(c.is_video),
            group: known_group.unwrap_or(c.is_group),
            outcome,
            seconds,
            outgoing,
        };
        let save = |call: CallInfo, missed: bool| -> Result<()> {
            let missed = missed && !outgoing;
            let extra = Extra::Call(call).to_json();
            if let Some(updated) = self.store.update_call(&chat_jid, &id, &call_text(&call), &extra, missed)? {
                self.emit(WaEvent::Update(Box::new(updated)));
                return Ok(());
            }
            let mut incoming = call_message(&chat_jid, &id, from, at, &call, extra, !missed);
            incoming.from_me = outgoing;
            if let Some(r) = self.store.add_message(&incoming, !c.offline)? {
                self.emit(WaEvent::Message(Box::new(MessageEvent { message: r.message, chat: r.chat, live: !c.offline && missed, offline: c.offline, filled: false, before: None })));
            }
            Ok(())
        };
        match c.status {
            CallStatus::Offer => {
                self.calls().insert(c.id.clone(), CallState { chat_jid: chat_jid.clone(), id: id.clone(), video: c.is_video, group: c.is_group, accepted_at: None, outgoing: false });
                if c.offline {
                    return Ok(());
                }
                let call = info(CallOutcome::Ringing, None);
                let incoming = call_message(&chat_jid, &id, from, at, &call, Extra::Call(call).to_json(), true);
                if let Some(r) = self.store.add_message(&incoming, true)? {
                    self.emit(WaEvent::Message(Box::new(MessageEvent { message: r.message, chat: r.chat, live: true, offline: false, filled: false, before: None })));
                }
                Ok(())
            }
            CallStatus::Accept => {
                if let Some(k) = self.calls().get_mut(&c.id) {
                    k.accepted_at = Some(now_ms());
                }
                if outgoing {
                    return Ok(());
                }
                save(info(CallOutcome::Elsewhere, None), false)
            }
            CallStatus::Reject => {
                self.calls().remove(&c.id);
                save(info(CallOutcome::Rejected, None), false)
            }
            CallStatus::Timeout => {
                self.calls().remove(&c.id);
                save(info(CallOutcome::Missed, None), true)
            }
            CallStatus::Terminate => {
                self.calls().remove(&c.id);
                if let Some(t) = accepted_at {
                    return save(info(CallOutcome::Connected, Some(((now_ms() - t) as f64 / 1000.0 + 0.5).floor() as i64)), false);
                }
                if known {
                    return save(info(CallOutcome::Missed, None), true);
                }
                Ok(())
            }
        }
    }

    /// Editar e reagir mudam uma mensagem já guardada.
    fn apply_action(&self, chat_jid: &str, action: Action, m: &WaMsg, quiet: bool) -> Result<()> {
        let at = Self::timestamp(m);
        let message = match action {
            Action::Reaction { id, emoji } => {
                let sender = if m.from_me { "me".to_owned() } else { m.participant.clone().unwrap_or_else(|| chat_jid.to_owned()) };
                self.store.set_reaction(chat_jid, &id, &sender, &emoji, Some(at))?
            }
            Action::Edit { id, text } => self.store.edit_message(chat_jid, &id, &text, Some(at))?.map(|r| r.message),
        };
        if let Some(message) = message
            && !quiet
        {
            self.emit_update(chat_jid, message)?;
        }
        Ok(())
    }

    /// Nome do autor em grupo: agenda, depois nome do perfil, depois número.
    fn author_name(&self, m: &WaMsg) -> Result<String> {
        let raw = match &m.participant_alt {
            Some(a) if is_pn(a) => Some(a.as_str()),
            _ => m.participant.as_deref(),
        };
        let push = m.push_name.filter(|p| !p.is_empty());
        let Some(raw) = raw else { return Ok(push.unwrap_or("Participante").to_owned()) };
        let jid = self.canonical(raw, m.participant_alt.as_deref())?;
        if !is_group(&jid)
            && let Some(known) = self.store.contact_name(&jid)?
        {
            return Ok(known);
        }
        Ok(match push {
            Some(p) => p.to_owned(),
            None if is_pn(&jid) => format!("+{}", user(&jid)),
            None => "Participante".into(),
        })
    }

    pub fn set_group_name(&self, jid: &str, subject: Option<&str>) -> Result<()> {
        let Some(subject) = subject.filter(|s| !s.is_empty()) else { return Ok(()) };
        if !is_group(jid) || !self.store.set_names(jid, &NamesIn { saved: Some(subject.to_owned()), push: None })? {
            return Ok(());
        }
        if let Some(chat) = self.store.get_chat(jid)?
            && chat.last_at > 0
        {
            self.emit(WaEvent::Chat(Box::new(chat)));
        }
        Ok(())
    }

    /// Contato da agenda ou do perfil (`contacts.upsert`/`update` do Baileys).
    pub fn apply_contact(&self, id: &str, lid: Option<&str>, pn: Option<&str>, name: Option<String>, notify: Option<String>, photo_changed: bool) -> Result<()> {
        if let (Some(l), Some(p)) = (lid, pn) {
            self.learn_lid(&normalized(l), &normalized(p))?;
        }
        let raw = pn.unwrap_or(id);
        if !is_conversation(raw) || is_group(raw) {
            return Ok(());
        }
        let jid = self.canonical(raw, None)?;
        if photo_changed {
            self.store.forget_photo(&jid)?;
        }
        if self.store.set_names(&jid, &NamesIn { saved: name, push: notify })?
            && let Some(chat) = self.store.get_chat(&jid)?
            && chat.last_at > 0
        {
            self.emit(WaEvent::Chat(Box::new(chat)));
        }
        Ok(())
    }

    /// Conversa lida em outro aparelho da conta: zera o contador e avisa a tela.
    pub fn read_elsewhere(&self, chat_jid: &str, ids: &[String], until_at: Option<i64>) -> Result<()> {
        if self.store.mark_read_elsewhere(chat_jid, ids, until_at)?
            && let Some(chat) = self.store.get_chat(chat_jid)?
        {
            self.emit(WaEvent::Read(Box::new(chat)));
        }
        Ok(())
    }

    /// Histórico do celular (`messaging-history.set`). Grava por chamada: `Store::tx` segura o escritor e
    /// chamadas aninhadas travariam, então não há uma transação única como no Node.
    pub fn apply_history(&self, h: &wa::HistorySync, sync_type: i32) {
        let total: usize = h.conversations.iter().map(|c| c.messages.len()).sum();
        self.diag(format!("histórico do celular (tipo {sync_type}): {} conversas, {total} mensagens", h.conversations.len()));
        let safe = |what: &str, r: Result<()>| {
            if let Err(e) = r {
                eprintln!("[whatsapp] {what} do histórico não foi gravado(a): {e:#}");
            }
        };
        for map in &h.phone_number_to_lid_mappings {
            if let (Some(pn), Some(lid)) = (map.pn_jid.as_deref(), map.lid_jid.as_deref()) {
                safe("vínculo LID", self.learn_lid(&normalized(lid), &normalized(pn)));
            }
        }
        let mut list: Vec<WaMsg> = Vec::with_capacity(total);
        for c in &h.conversations {
            if !is_conversation(&c.id) {
                continue;
            }
            safe("conversa", self.history_chat(c));
            let alt = if is_lid(&c.id) { c.pn_jid.as_deref() } else { c.lid_jid.as_deref() };
            list.extend(c.messages.iter().filter_map(|m| m.message.as_option()).filter_map(|w| WaMsg::from_web(w, alt)));
        }
        for p in &h.pushnames {
            if let Some(id) = p.id.as_deref() {
                safe("contato", self.apply_contact(id, None, None, None, p.pushname.clone(), false));
            }
        }
        let list = chronological(list, |m| m.timestamp);
        self.ingest_all(&list, false, true, false);
        self.emit(WaEvent::Reload);
    }

    fn history_chat(&self, c: &wa::Conversation) -> Result<()> {
        let jid = self.canonical(&c.id, c.pn_jid.as_deref())?;
        let unread = c.unread_count.unwrap_or(0) as i64;
        self.store.ensure_chat(&jid, &ChatInit { status: Some(if unread > 0 { "aberta" } else { "resolvida" }.into()), unread: Some(unread.max(0)) })?;
        if let Some(name) = c.name.as_ref().filter(|n| !n.is_empty()) {
            self.store.set_names(&jid, &NamesIn { saved: Some(name.clone()), push: None })?;
        }
        if let Some(archived) = c.archived {
            self.store.update_chat(&jid, &ChatPatch { archived: Some(archived), ..Default::default() }, None)?;
        }
        if let Some(end) = c.mute_end_time {
            self.store.update_chat(&jid, &ChatPatch { muted_until: Some(muted_until_of(end as i64)), ..Default::default() }, None)?;
        }
        if c.pinned.is_some_and(|p| p != 0) && self.store.get_chat(&jid)?.is_some_and(|x| x.pinned_at.is_none()) {
            self.store.update_chat(&jid, &ChatPatch { pinned: Some(true), ..Default::default() }, None)?;
        }
        if let Some(e) = c.ephemeral_expiration {
            self.store.set_ephemeral(&jid, (e != 0).then_some(e as i64))?;
        }
        if c.marked_as_unread == Some(true) {
            self.store.update_chat(&jid, &ChatPatch { marked_unread: Some(true), ..Default::default() }, None)?;
        }
        Ok(())
    }
}

fn ephemeral_text(who: &str, seconds: i64) -> String {
    if seconds != 0 {
        format!("{who} ativou as mensagens temporárias. Novas mensagens somem em {}.", ephemeral_label(seconds))
    } else {
        format!("{who} desativou as mensagens temporárias.")
    }
}

fn call_message(chat_jid: &str, id: &str, from: &str, at: i64, call: &CallInfo, extra: String, silent: bool) -> IncomingMessage {
    IncomingMessage {
        chat_jid: chat_jid.to_owned(),
        id: id.to_owned(),
        raw_jid: from.to_owned(),
        from_me: false,
        at,
        text: call_text(call),
        kind: "call".into(),
        extra: Some(extra),
        silent: Some(silent),
        forwarded: None,
        participant: None,
        media: None,
        quoted: None,
        ack: None,
        contacts: None,
        raw: None,
    }
}

/// Texto da citação: em grupo tira o "Nome: " que a ingestão põe na frente.
pub fn quote_text<'t>(text: &'t str, participant: Option<&str>, from_me: bool) -> &'t str {
    if participant.is_none() || from_me {
        return text;
    }
    match text.find(": ") {
        Some(i) if i > 0 && text[..i].encode_utf16().count() <= 60 => &text[i + 2..],
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JID: &str = "5521988880001@s.whatsapp.net";

    fn core(nome: &str) -> Core {
        let dir = std::env::temp_dir().join(format!("inbox-ingest-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(Store::open(dir.join("inbox.db").to_str().unwrap()).unwrap());
        Core::new(store, broadcast::channel(16).0)
    }

    fn ev(status: CallStatus) -> CallEv {
        CallEv { id: "C1".into(), from: JID.into(), caller_pn: None, group_jid: None, is_group: false, is_video: false, offline: false, at_secs: None, status }
    }

    fn registro(core: &Core) -> Vec<(bool, String)> {
        core.store.list_messages(JID, None, 10).unwrap().into_iter().filter(|m| m.kind == "call").map(|m| (m.from_me, m.text)).collect()
    }

    #[test]
    fn chamada_feita_atendida_grava_duracao_como_minha() {
        let core = core("feita-atendida");
        core.dial_call("C1", JID, false);
        core.on_call(&ev(CallStatus::Accept)).unwrap();
        assert!(registro(&core).is_empty(), "atender não grava \"atendida em outro aparelho\"");
        core.on_call(&ev(CallStatus::Terminate)).unwrap();
        assert_eq!(registro(&core), vec![(true, "Chamada de voz".to_owned())]);
        core.on_call(&ev(CallStatus::Terminate)).unwrap();
        assert_eq!(registro(&core).len(), 1, "o segundo fim não duplica");
    }

    #[test]
    fn chamada_feita_com_video_sai_como_de_video() {
        let core = core("feita-video");
        core.dial_call("C1", JID, true);
        core.on_call(&ev(CallStatus::Accept)).unwrap();
        core.calls().get_mut("C1").unwrap().accepted_at = Some(now_ms() - 65_000);
        core.on_call(&ev(CallStatus::Terminate)).unwrap();
        assert_eq!(registro(&core), vec![(true, "Chamada de vídeo · 1 min".to_owned())]);
    }

    #[test]
    fn chamada_feita_sem_resposta_nao_conta_como_nao_lida() {
        let core = core("feita-sem-resposta");
        core.dial_call("C1", JID, false);
        core.on_call(&ev(CallStatus::Terminate)).unwrap();
        assert_eq!(registro(&core), vec![(true, "Chamada de voz não atendida".to_owned())]);
        assert_eq!(core.store.get_chat(JID).unwrap().map(|c| c.unread).unwrap_or(0), 0);
    }

    #[test]
    fn chamada_feita_recusada() {
        let core = core("feita-recusada");
        core.dial_call("C1", JID, false);
        core.on_call(&ev(CallStatus::Reject)).unwrap();
        assert_eq!(registro(&core), vec![(true, "Chamada de voz recusada".to_owned())]);
    }

    #[test]
    fn chamada_de_video_perdida_e_recusada() {
        for (nome, status, texto) in [("video-perdida", CallStatus::Terminate, "perdida"), ("video-recusada", CallStatus::Reject, "recusada")] {
            let core = core(nome);
            core.on_call(&CallEv { is_video: true, ..ev(CallStatus::Offer) }).unwrap();
            // O fim chega sem dizer que era vídeo: vale o que veio na oferta.
            core.on_call(&ev(status)).unwrap();
            assert_eq!(registro(&core), vec![(false, format!("Chamada de vídeo {texto}"))]);
        }
    }

    fn open_core(tag: &str) -> (Core, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("inbox-wa-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(dir.join("t.db").to_str().unwrap()).unwrap();
        (Core::new(Arc::new(store), broadcast::channel(16).0), dir)
    }

    #[test]
    fn fusao_com_trancada_manda_recarregar_a_lista() {
        for (locked, reloads) in [(true, true), (false, false)] {
            let core = core(&format!("fusao-{locked}"));
            let lid = "77@lid";
            for jid in [lid, JID] {
                core.store.ensure_chat(jid, &ChatInit::default()).unwrap();
            }
            core.store.set_locked(lid, locked).unwrap();
            let mut events = core.events.subscribe();
            core.learn_lid(lid, JID).unwrap();
            let seen: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
            assert_eq!(seen.iter().any(|e| matches!(e, WaEvent::Reload)), reloads);
        }
    }

    #[test]
    fn trancado_que_troca_de_numero_continua_trancado() {
        let new = "5512999990009@s.whatsapp.net";
        for lid in [None, Some("77@lid")] {
            let core = core(&format!("troca-{}", lid.is_some()));
            core.store.ensure_chat(JID, &ChatInit::default()).unwrap();
            core.store.set_locked(JID, true).unwrap();
            let mut events = core.events.subscribe();
            core.number_changed(JID, new, lid).unwrap();
            assert!(core.store.is_locked(new).unwrap() && core.store.is_locked(JID).unwrap());
            assert!(matches!(events.try_recv(), Ok(WaEvent::Reload)));
            // Quem não está trancado não passa a estar.
            core.number_changed("5512999990010@s.whatsapp.net", "5512999990011@s.whatsapp.net", None).unwrap();
            assert!(!core.store.is_locked("5512999990011@s.whatsapp.net").unwrap());
        }
    }

    fn notice_text(core: &Core, chat: &str, id: &str) -> Option<(String, String)> {
        core.store.list_messages(chat, None, 50).unwrap().into_iter().find(|m| m.id == id).map(|m| (m.text, m.kind))
    }

    /// Troca de foto do grupo (o `PictureUpdate` virado stub ICON): a foto guardada sai e o aviso do Node entra na conversa.
    #[test]
    fn troca_de_foto_do_grupo() {
        let (core, dir) = open_core("foto-grupo");
        let group = "120363000000000001@g.us";
        core.store.set_photo(group, Some("antiga.jpg"), None).unwrap();
        assert!(core.store.get_photo(group).unwrap().is_some());

        let m = crate::events::picture_stub(group, Some("5511999990000@s.whatsapp.net".into()), Some("77"), 1_700_000_000);
        core.ingest(&m, true, false).unwrap();
        assert!(core.store.get_photo(group).unwrap().is_none(), "a foto antiga tem de sair do cache");
        assert_eq!(notice_text(&core, group, "icon-77"), Some(("+5511999990000 mudou a foto do grupo".into(), "system".into())));

        // A mesma notificação entregue de novo não duplica o aviso.
        core.ingest(&m, true, false).unwrap();
        assert_eq!(core.store.list_messages(group, None, 50).unwrap().iter().filter(|x| x.id == "icon-77").count(), 1);

        // Trocada por outro aparelho da própria conta.
        core.set_me(Some("5511888880000@s.whatsapp.net".into()), None);
        let mut mine = crate::events::picture_stub(group, Some("5511888880000@s.whatsapp.net".into()), None, 1_700_000_100);
        mine.from_me = core.is_me(mine.participant.as_deref());
        core.ingest(&mine, true, false).unwrap();
        assert_eq!(notice_text(&core, group, "icon-1700000100").map(|(t, _)| t), Some("Você mudou a foto do grupo".into()));
        let _ = std::fs::remove_dir_all(dir);
    }
}
