//! Eventos do whatsapp-rust no formato que a ingestão entende (o que o Baileys entregava pronto):
//! mensagem → `WaMsg`, aviso de grupo → stub, ligação → `CallEv`, recibo → status, presença → estado.

use inbox_core::wa::PresenceState;
use whatsapp_rust::Jid;
use whatsapp_rust::wacore::stanza::groups::{GroupNotificationAction as G, GroupParticipantInfo};
use whatsapp_rust::wacore::types::call::{CallAction, IncomingCall};
use whatsapp_rust::wacore::types::message::MessageInfo;
use whatsapp_rust::wacore::types::presence::{ChatActivity, ReceiptType};
use whatsapp_rust::waproto::whatsapp as wa;

use crate::ingest::{CallEv, CallStatus, WaMsg, stub};

pub fn s(j: &Jid) -> String {
    j.to_string()
}

/// Origem de uma mensagem já em texto: conversa, autor e os pares número/LID.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Origin {
    pub chat: String,
    pub sender: String,
    pub from_me: bool,
    pub group: bool,
    pub sender_alt: Option<String>,
    pub recipient_alt: Option<String>,
}

impl Origin {
    pub fn of(info: &MessageInfo) -> Self {
        let src = &info.source;
        Origin {
            chat: s(&src.chat),
            sender: s(&src.sender),
            from_me: src.is_from_me,
            group: src.is_group,
            sender_alt: src.sender_alt.as_ref().map(s),
            recipient_alt: src.recipient_alt.as_ref().map(s),
        }
    }

    /// Par número/LID da conversa 1:1: do contato que mandou, ou do destinatário quando mandei de outro aparelho.
    pub fn chat_alt(&self) -> Option<&str> {
        if self.group {
            None
        } else if self.from_me {
            self.recipient_alt.as_deref()
        } else {
            self.sender_alt.as_deref()
        }
    }

    /// Chave da mensagem como o `WAMessage` do Baileys (sem conteúdo).
    pub fn wa_msg<'a>(&self, id: &str, push_name: Option<&'a str>, timestamp: i64) -> WaMsg<'a> {
        WaMsg {
            remote_jid: self.chat.clone(),
            remote_jid_alt: self.chat_alt().map(str::to_owned),
            from_me: self.from_me,
            id: id.to_owned(),
            participant: self.group.then(|| self.sender.clone()),
            participant_alt: if self.group { self.sender_alt.clone() } else { None },
            push_name: push_name.filter(|n| !n.is_empty()),
            timestamp,
            ..Default::default()
        }
    }
}

/// Mensagem recebida (ao vivo ou da fila offline).
pub fn inbound<'a>(info: &'a MessageInfo, message: &'a wa::Message) -> WaMsg<'a> {
    let mut m = Origin::of(info).wa_msg(info.id.as_str(), Some(info.push_name.as_str()), info.timestamp.as_secs());
    m.message = Some(message);
    m
}

/// Mensagem que não deu para decifrar: aviso "aguardando mensagem", como o stub CIPHERTEXT do Baileys.
pub fn undecryptable(info: &MessageInfo) -> WaMsg<'_> {
    let mut m = Origin::of(info).wa_msg(info.id.as_str(), Some(info.push_name.as_str()), info.timestamp.as_secs());
    m.stub_type = Some(stub::CIPHERTEXT);
    m
}

/// O que um recibo muda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Receipt {
    /// Recibo de mensagem minha: status de entrega (3 entregue, 4 lida, 5 ouvida).
    Mine(i64),
    /// Outro aparelho meu leu (ou ouviu) mensagens da conversa.
    ReadHere,
}

pub fn receipt_of(t: &ReceiptType) -> Option<Receipt> {
    Some(match t {
        ReceiptType::Delivered => Receipt::Mine(3),
        ReceiptType::Read => Receipt::Mine(4),
        ReceiptType::Played => Receipt::Mine(5),
        ReceiptType::ReadSelf | ReceiptType::PlayedSelf => Receipt::ReadHere,
        _ => return None,
    })
}

/// Digitando/gravando; parado vira None (a tela some com o aviso).
pub fn activity_state(a: &ChatActivity) -> Option<PresenceState> {
    match a {
        ChatActivity::Typing => Some(PresenceState::Composing),
        ChatActivity::RecordingAudio => Some(PresenceState::Recording),
        _ => None,
    }
}

/// Pessoa citada num aviso de grupo, no JSON que o Baileys põe nos parâmetros do stub.
pub fn person_param(jid: &str, phone: Option<&str>) -> String {
    let mut o = serde_json::Map::new();
    o.insert("id".into(), jid.into());
    if let Some(p) = phone {
        o.insert("phoneNumber".into(), p.into());
    }
    serde_json::Value::Object(o).to_string()
}

fn people(list: &[GroupParticipantInfo]) -> Vec<String> {
    list.iter().map(|p| person_param(&s(&p.jid), p.phone_number.as_ref().map(s).as_deref())).collect()
}

fn on_off(on: bool) -> Vec<String> {
    vec![if on { "on" } else { "off" }.into()]
}

/// Aviso de grupo → (tipo do stub, parâmetros), como o `messageStubType` do Baileys.
/// `actor`: quem fez a mudança (para "saiu" × "removeu").
pub fn group_stub(action: &G, actor: Option<&str>) -> Option<(i32, Vec<String>)> {
    use stub::*;
    Some(match action {
        G::Add { participants, reason, .. } => (if reason.as_deref() == Some("invite") { INVITE } else { ADD }, people(participants)),
        G::Remove { participants, .. } => {
            let alone = matches!(participants.as_slice(), [p] if actor.is_some_and(|a| crate::jid::normalized(a) == crate::jid::normalized(&s(&p.jid))));
            (if alone { LEAVE } else { REMOVE }, people(participants))
        }
        G::Promote { participants, .. } => (PROMOTE, people(participants)),
        G::Demote { participants, .. } => (DEMOTE, people(participants)),
        G::Subject { subject, .. } => (SUBJECT, vec![subject.clone()]),
        G::Description { .. } => (DESCRIPTION, vec![]),
        G::Locked { .. } => (RESTRICT, on_off(true)),
        G::Unlocked => (RESTRICT, on_off(false)),
        G::Announce => (ANNOUNCE, on_off(true)),
        G::NotAnnounce => (ANNOUNCE, on_off(false)),
        G::Ephemeral { expiration, .. } => (EPHEMERAL, vec![expiration.to_string()]),
        G::Create { .. } => (CREATE, vec![]),
        _ => return None,
    })
}

/// Foto de grupo trocada ou apagada. Não vem como aviso de grupo (`w:gp2`): o WhatsApp manda
/// `<notification type="picture">` e a biblioteca entrega `PictureUpdate` com o grupo e quem trocou. Vira o stub
/// GROUP_CHANGE_ICON que o Baileys montava (autor no participante, id da foto no parâmetro), e a ingestão
/// apaga a foto guardada e grava "X mudou a foto do grupo". O `PictureUpdate` não traz o id da notificação:
/// o aviso usa o id da foto (ou a hora, quando a foto foi apagada), então a mesma notificação reentregue não duplica.
pub fn picture_stub(group: &str, author: Option<String>, picture_id: Option<&str>, at_secs: i64) -> WaMsg<'static> {
    let picture_id = picture_id.filter(|p| !p.is_empty());
    WaMsg {
        remote_jid: group.to_owned(),
        id: format!("icon-{}", picture_id.map_or_else(|| at_secs.to_string(), str::to_owned)),
        participant: author,
        timestamp: at_secs,
        stub_type: Some(stub::ICON),
        stub_params: picture_id.map(str::to_owned).into_iter().collect(),
        ..Default::default()
    }
}

/// Id do aviso: o da notificação; várias ações na mesma notificação ganham sufixo.
pub fn stub_id(notification_id: Option<&str>, index: u32, group: &str, at_secs: i64) -> String {
    let base = match notification_id {
        Some(id) if !id.is_empty() => id.to_owned(),
        _ => format!("{}-{at_secs}", crate::jid::user(group)),
    };
    if index == 0 { base } else { format!("{base}-{index}") }
}

/// Ligação no formato do `WACallEvent` do Baileys; None para sinais que não mudam nada na tela.
pub fn call_of(c: &IncomingCall) -> Option<CallEv> {
    let at_secs = c.timestamp.map(|t| t.as_secs());
    let base = |id: &str, creator: &Jid, status: CallStatus| CallEv {
        id: id.to_owned(),
        from: s(creator),
        caller_pn: None,
        group_jid: None,
        is_group: false,
        is_video: false,
        offline: c.offline,
        at_secs,
        status,
    };
    Some(match &c.action {
        CallAction::Offer { call_id, call_creator, caller_pn, is_video, group_jid, .. } => {
            let mut ev = base(call_id, call_creator, CallStatus::Offer);
            ev.caller_pn = caller_pn.as_ref().map(s);
            ev.group_jid = group_jid.as_ref().map(s);
            ev.is_group = group_jid.is_some();
            ev.is_video = *is_video;
            ev
        }
        CallAction::OfferNotice { call_id, call_creator, is_video, is_group, .. } => {
            let mut ev = base(call_id, call_creator, CallStatus::Offer);
            ev.is_video = *is_video;
            ev.is_group = *is_group;
            ev
        }
        CallAction::Accept { call_id, call_creator, .. } => base(call_id, call_creator, CallStatus::Accept),
        CallAction::Reject { call_id, call_creator, .. } => base(call_id, call_creator, CallStatus::Reject),
        CallAction::Terminate { call_id, call_creator, .. } => base(call_id, call_creator, CallStatus::Terminate),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(chat: &str, sender: &str, from_me: bool, group: bool) -> Origin {
        Origin { chat: chat.into(), sender: sender.into(), from_me, group, sender_alt: Some("5511@s.whatsapp.net".into()), recipient_alt: Some("5522@s.whatsapp.net".into()) }
    }

    #[test]
    fn chave_igual_a_do_baileys() {
        let m = origin("99@lid", "99@lid", false, false).wa_msg("A1", Some(""), 10);
        assert_eq!((m.remote_jid_alt.as_deref(), m.participant, m.push_name, m.timestamp), (Some("5511@s.whatsapp.net"), None, None, 10));
        let mine = origin("98@lid", "1@lid", true, false).wa_msg("A2", Some("Eu"), 0);
        assert_eq!((mine.remote_jid_alt.as_deref(), mine.from_me), (Some("5522@s.whatsapp.net"), true));
        let g = origin("1-2@g.us", "7:3@lid", false, true).wa_msg("A3", Some("Ana"), 5);
        assert_eq!((g.remote_jid_alt, g.participant.as_deref(), g.participant_alt.as_deref(), g.push_name), (None, Some("7:3@lid"), Some("5511@s.whatsapp.net"), Some("Ana")));
    }

    #[test]
    fn recibos_e_presenca() {
        assert_eq!(receipt_of(&ReceiptType::Delivered), Some(Receipt::Mine(3)));
        assert_eq!(receipt_of(&ReceiptType::Read), Some(Receipt::Mine(4)));
        assert_eq!(receipt_of(&ReceiptType::Played), Some(Receipt::Mine(5)));
        assert_eq!(receipt_of(&ReceiptType::ReadSelf), Some(Receipt::ReadHere));
        assert_eq!(receipt_of(&ReceiptType::Retry), None);
        assert_eq!(activity_state(&ChatActivity::Typing), Some(PresenceState::Composing));
        assert_eq!(activity_state(&ChatActivity::RecordingAudio), Some(PresenceState::Recording));
        assert_eq!(activity_state(&ChatActivity::Idle), None);
    }

    #[test]
    fn avisos_de_grupo() {
        let p: serde_json::Value = serde_json::from_str(&person_param("7@lid", Some("5511@s.whatsapp.net"))).unwrap();
        assert_eq!((p["id"].as_str(), p["phoneNumber"].as_str()), (Some("7@lid"), Some("5511@s.whatsapp.net")));
        assert_eq!(person_param("5511@s.whatsapp.net", None), r#"{"id":"5511@s.whatsapp.net"}"#);
        assert_eq!(group_stub(&G::Announce, None), Some((stub::ANNOUNCE, vec!["on".to_string()])));
        assert_eq!(group_stub(&G::Unlocked, None), Some((stub::RESTRICT, vec!["off".to_string()])));
        assert_eq!(group_stub(&G::RevokeInvite, None), None);
        assert_eq!(stub_id(Some("N1"), 0, "1-2@g.us", 9), "N1");
        assert_eq!(stub_id(Some("N1"), 2, "1-2@g.us", 9), "N1-2");
        assert_eq!(stub_id(None, 0, "1-2@g.us", 9), "1-2-9");
    }

    #[test]
    fn foto_do_grupo_vira_aviso() {
        let m = picture_stub("1-2@g.us", Some("7@lid".into()), Some("1733650000"), 9);
        assert_eq!((m.remote_jid.as_str(), m.id.as_str(), m.participant.as_deref()), ("1-2@g.us", "icon-1733650000", Some("7@lid")));
        assert_eq!((m.stub_type, m.stub_params.clone(), m.timestamp, m.from_me), (Some(stub::ICON), vec!["1733650000".to_string()], 9, false));
        assert!(m.message.is_none());
        // Foto apagada: sem id da foto, o aviso usa a hora e fica sem parâmetro (como o Baileys).
        let removed = picture_stub("1-2@g.us", None, None, 9);
        assert_eq!((removed.id.as_str(), removed.stub_params.len(), removed.participant), ("icon-9", 0, None));
        assert_eq!(picture_stub("1-2@g.us", None, Some(""), 9).id, "icon-9");
    }
}
