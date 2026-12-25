use std::sync::Mutex;

use async_trait::async_trait;
use inbox_core::inputs::{MessageKeyRef, ReadKey};
use inbox_core::types::{Message, QuickReply};
use inbox_core::wa::*;
use tokio::sync::broadcast;

use super::*;

/// Só o pareamento responde; guarda os números que chegaram ao "WhatsApp".
struct Fake {
    answer: Result<&'static str, PairFailure>,
    asked: Mutex<Vec<String>>,
}

fn fake(answer: Result<&'static str, PairFailure>) -> Fake {
    Fake { answer, asked: Mutex::default() }
}

#[rustfmt::skip]
#[async_trait]
impl WaClient for Fake {
    fn state(&self) -> ConnectionState {
        ConnectionState::booting()
    }
    async fn pair_with_phone(&self, phone: &str) -> anyhow::Result<PairCode> {
        self.asked.lock().unwrap().push(phone.to_owned());
        let code = self.answer?.to_owned();
        Ok(PairCode { code, expires_in: 180 })
    }
    fn subscribe(&self) -> broadcast::Receiver<WaEvent> {
        unimplemented!()
    }
    async fn start(&self) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn stop(&self) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn logout(&self) -> anyhow::Result<()> {
        unimplemented!()
    }
    fn wake(&self, _: Option<&str>) {
        unimplemented!()
    }
    async fn send(&self, _: &str, _: &str, _: SendOptions) -> anyhow::Result<Option<String>> {
        unimplemented!()
    }
    async fn send_media(&self, _: &str, _: OutgoingFile, _: SendOptions) -> anyhow::Result<Option<String>> {
        unimplemented!()
    }
    async fn send_album(&self, _: &str, _: Vec<OutgoingFile>, _: SendOptions) -> anyhow::Result<Vec<String>> {
        unimplemented!()
    }
    async fn send_poll(&self, _: &str, _: &str, _: &[String], _: bool) -> anyhow::Result<Option<String>> {
        unimplemented!()
    }
    async fn vote_poll(&self, _: &str, _: &str, _: &[String]) -> anyhow::Result<Option<Message>> {
        unimplemented!()
    }
    async fn send_location(&self, _: &str, _: Place) -> anyhow::Result<Option<String>> {
        unimplemented!()
    }
    async fn send_contacts(&self, _: &str, _: &[ContactCard]) -> anyhow::Result<Option<String>> {
        unimplemented!()
    }
    async fn edit_sent(&self, _: &str, _: &str, _: &str) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn react(&self, _: &str, _: &str, _: &str) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn delete_for_everyone(&self, _: &MessageKeyRef) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn delete_for_me(&self, _: &MessageKeyRef) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn star(&self, _: &str, _: &str, _: bool) -> anyhow::Result<bool> {
        unimplemented!()
    }
    async fn pin_message(&self, _: &str, _: &str, _: Option<i64>) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn reupload_media(&self, _: &str, _: &str, _: &MediaRef) -> anyhow::Result<ReuploadedMedia> {
        unimplemented!()
    }
    async fn fetch_older(&self, _: &str, _: Option<u32>) -> anyhow::Result<bool> {
        unimplemented!()
    }
    async fn mark_read(&self, _: &[ReadKey]) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn sync_unread(&self, _: &str, _: bool) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn set_archived(&self, _: &str, _: bool) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn set_muted(&self, _: &str, _: Option<i64>) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn set_chat_pinned(&self, _: &str, _: bool) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn set_chat_labels(&self, _: &str, _: &[String], _: &[String]) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn sync_delete_chat(&self, _: &str) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn set_ephemeral(&self, _: &str, _: i64) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn set_blocked(&self, _: &str, _: bool) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn watch_presence(&self, _: &str) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn typing(&self, _: &str, _: TypingState) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn check_number(&self, _: &str) -> anyhow::Result<Option<String>> {
        unimplemented!()
    }
    async fn sync_contact(&self, _: &str, _: &str, _: &str) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn remove_contact(&self, _: &str) -> anyhow::Result<()> {
        unimplemented!()
    }
    fn conversation_of(&self, _: &str) -> String {
        unimplemented!()
    }
    async fn photo_url(&self, _: &str, _: bool) -> anyhow::Result<Option<String>> {
        unimplemented!()
    }
    async fn profile(&self, _: &str) -> anyhow::Result<Profile> {
        unimplemented!()
    }
    async fn participants(&self, _: &str) -> anyhow::Result<Vec<Participant>> {
        unimplemented!()
    }
    async fn create_group(&self, _: &str, _: &[String]) -> anyhow::Result<String> {
        unimplemented!()
    }
    async fn update_participants(&self, _: &str, _: &[String], _: ParticipantAction) -> anyhow::Result<Vec<ParticipantResult>> {
        unimplemented!()
    }
    async fn update_group_info(&self, _: &str, _: GroupInfo) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn set_group_photo(&self, _: &str, _: Option<Vec<u8>>) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn leave_group(&self, _: &str) -> anyhow::Result<()> {
        unimplemented!()
    }
    async fn accept_invite(&self, _: &str, _: &str) -> anyhow::Result<String> {
        unimplemented!()
    }
    async fn business_labels(&self) -> anyhow::Result<LabelsFound> {
        unimplemented!()
    }
    async fn business_quick_replies(&self) -> anyhow::Result<Vec<QuickReply>> {
        unimplemented!()
    }
    async fn invite_link(&self, _: &str, _: bool) -> anyhow::Result<String> {
        unimplemented!()
    }
    async fn set_group_setting(&self, _: &str, _: GroupSetting) -> anyhow::Result<()> {
        unimplemented!()
    }
}

async fn failure(wa: &dyn WaClient, disabled: bool, phone: &str) -> (u16, String) {
    let e = request(wa, disabled, phone).await.err().expect("era para falhar");
    (e.status.as_u16(), e.message)
}

#[test]
fn numero_vira_so_digitos() {
    for (raw, digits) in [("+55 (11) 90000-0000", "5511900000000"), (" +55 11 3000-0000", "551130000000"), ("+1 555 123 4567", "15551234567")] {
        assert_eq!(normalize(raw).ok().as_deref(), Some(digits), "{raw}");
    }
    // Curto, longo, sem DDD, zero antes do DDD, começando em zero, com letra e sem o "+".
    for raw in ["", "+55 ", "1234567", "1234567890123456", "+55 90000-0000", "+55 011 90000-0000", "+011 90000-0000", "+55 11 9000a-0000", "11 90000-0000", "55 11 90000-0000"] {
        assert!(normalize(raw).is_err(), "{raw}");
    }
}

#[tokio::test]
async fn sucesso_manda_so_digitos_e_devolve_o_codigo() {
    let wa = fake(Ok("ABCD1234"));
    let code = request(&wa, false, "+55 11 90000-0000").await.ok().unwrap();
    assert_eq!(serde_json::to_value(&code).unwrap(), serde_json::json!({ "code": "ABCD1234", "expiresIn": 180 }));
    assert_eq!(*wa.asked.lock().unwrap(), ["5511900000000"]);
}

#[tokio::test]
async fn numero_invalido_nao_chama_o_whatsapp() {
    let wa = fake(Ok("ABCD1234"));
    assert_eq!(failure(&wa, false, "+55 123").await, (400, BAD_PHONE.to_owned()));
    assert!(wa.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn falhas_do_whatsapp_viram_status() {
    for (f, status) in [(PairFailure::Refused, 502), (PairFailure::NotAllowed, 502), (PairFailure::NoAnswer, 502), (PairFailure::NotReady, 503), (PairFailure::AlreadyConnected, 409), (PairFailure::Busy, 409)] {
        assert_eq!(failure(&fake(Err(f)), false, "+55 11 90000-0000").await, (status, f.to_string()));
    }
}

#[tokio::test]
async fn cliente_indisponivel_responde_503() {
    let off = DisabledWa::new();
    assert_eq!(failure(&off, true, "+55 11 90000-0000").await, (503, WA_DISABLED_ERROR.to_owned()));
    assert_eq!(failure(&off, false, "+55 11 90000-0000").await, (503, WA_STARTING_ERROR.to_owned()));
}
