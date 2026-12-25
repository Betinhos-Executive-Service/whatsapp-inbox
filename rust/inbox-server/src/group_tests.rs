//! Rotas de link de convite e permissões do grupo, com um WhatsApp falso.

use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use async_trait::async_trait;
use inbox_core::inputs::{ChatInit, MessageKeyRef, ReadKey};
use inbox_core::types::{Message, QuickReply};
use inbox_core::wa::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::broadcast;

use crate::{Config, Running, start_with};

const GROUP: &str = "120363000000000001%40g.us";
const PERSON: &str = "5511900000000%40s.whatsapp.net";

/// Anota o que as rotas pediram; `fail` simula a recusa do WhatsApp. O resto não é usado aqui.
#[derive(Default)]
pub(crate) struct FakeWa {
    calls: Mutex<Vec<String>>,
    fail: bool,
    /// Vídeo da chamada em curso.
    pub video: Mutex<Option<inbox_core::call_video::Frames>>,
    pub call: Mutex<Option<inbox_core::calls::Call>>,
    /// A própria câmera na chamada.
    pub own: Mutex<Option<inbox_core::call_video::Frames>>,
    /// Conectado e com chamadas.
    pub online: std::sync::atomic::AtomicBool,
}

impl FakeWa {
    pub fn said(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn online(&self) -> bool {
        self.online.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn on_call(&self, what: String) -> Result<inbox_core::calls::Call> {
        self.record(what)?;
        Ok(self.call.lock().unwrap().clone().ok_or(inbox_core::calls::CallFailure::NotFound)?)
    }

    fn record(&self, call: String) -> Result<()> {
        self.calls.lock().unwrap().push(call);
        if self.fail {
            bail!("not-authorized");
        }
        Ok(())
    }
}

#[async_trait]
impl WaClient for FakeWa {
    async fn invite_link(&self, jid: &str, reset: bool) -> Result<String> {
        self.record(format!("invite_link {jid} {reset}"))?;
        Ok(format!("https://chat.whatsapp.com/{}", if reset { "NOVO" } else { "ATUAL" }))
    }
    async fn set_group_setting(&self, _: &str, setting: GroupSetting) -> Result<()> {
        self.record(format!("{setting:?}"))
    }

    fn current_call(&self) -> Option<inbox_core::calls::Call> {
        self.call.lock().unwrap().clone()
    }
    fn call_video(&self) -> Option<inbox_core::call_video::Frames> { self.video.lock().unwrap().clone() }
    fn own_video(&self) -> Option<inbox_core::call_video::Frames> { self.own.lock().unwrap().clone() }
    fn calls_supported(&self) -> bool { self.online() }
    fn release_camera(&self) { let _ = self.record("release_camera".into()); }
    async fn start_call(&self, jid: &str, video: bool) -> Result<inbox_core::calls::Call> { self.on_call(format!("start_call {jid} {video}")) }
    async fn accept_call(&self, id: &str, camera: bool) -> Result<inbox_core::calls::Call> { self.on_call(format!("accept_call {id} {camera}")) }
    async fn call_camera(&self, id: &str, on: bool, device: Option<&str>) -> Result<inbox_core::calls::Call> { self.on_call(format!("call_camera {id} {on} {device:?}")) }
    async fn call_video_request(&self, id: &str, accept: bool) -> Result<inbox_core::calls::Call> { self.on_call(format!("call_video_request {id} {accept}")) }
    fn state(&self) -> ConnectionState {
        if self.online() { ConnectionState { status: ConnectionStatus::Conectado, error: None, ..ConnectionState::disabled() } } else { ConnectionState::disabled() }
    }
    fn subscribe(&self) -> broadcast::Receiver<WaEvent> { broadcast::channel(1).0.subscribe() }
    fn wake(&self, _: Option<&str>) {}
    fn conversation_of(&self, jid: &str) -> String { jid.to_string() }
    async fn start(&self) -> Result<()> { Ok(()) }
    async fn stop(&self) -> Result<()> { Ok(()) }
    async fn logout(&self) -> Result<()> { unimplemented!() }
    async fn send(&self, _: &str, _: &str, _: SendOptions) -> Result<Option<String>> { unimplemented!() }
    async fn send_media(&self, _: &str, _: OutgoingFile, _: SendOptions) -> Result<Option<String>> { unimplemented!() }
    async fn send_album(&self, _: &str, _: Vec<OutgoingFile>, _: SendOptions) -> Result<Vec<String>> { unimplemented!() }
    async fn send_poll(&self, _: &str, _: &str, _: &[String], _: bool) -> Result<Option<String>> { unimplemented!() }
    async fn vote_poll(&self, _: &str, _: &str, _: &[String]) -> Result<Option<Message>> { unimplemented!() }
    async fn send_location(&self, _: &str, _: Place) -> Result<Option<String>> { unimplemented!() }
    async fn send_contacts(&self, _: &str, _: &[ContactCard]) -> Result<Option<String>> { unimplemented!() }
    async fn edit_sent(&self, _: &str, _: &str, _: &str) -> Result<()> { unimplemented!() }
    async fn react(&self, _: &str, _: &str, _: &str) -> Result<()> { unimplemented!() }
    async fn delete_for_everyone(&self, _: &MessageKeyRef) -> Result<()> { unimplemented!() }
    async fn delete_for_me(&self, _: &MessageKeyRef) -> Result<()> { unimplemented!() }
    async fn star(&self, _: &str, _: &str, _: bool) -> Result<bool> { unimplemented!() }
    async fn pin_message(&self, _: &str, _: &str, _: Option<i64>) -> Result<()> { unimplemented!() }
    async fn reupload_media(&self, _: &str, _: &str, _: &MediaRef) -> Result<ReuploadedMedia> { unimplemented!() }
    async fn fetch_older(&self, _: &str, _: Option<u32>) -> Result<bool> { unimplemented!() }
    async fn mark_read(&self, _: &[ReadKey]) -> Result<()> { unimplemented!() }
    async fn sync_unread(&self, _: &str, _: bool) -> Result<()> { unimplemented!() }
    async fn set_archived(&self, _: &str, _: bool) -> Result<()> { unimplemented!() }
    async fn set_muted(&self, _: &str, _: Option<i64>) -> Result<()> { unimplemented!() }
    async fn set_chat_pinned(&self, _: &str, _: bool) -> Result<()> { unimplemented!() }
    async fn set_chat_labels(&self, _: &str, _: &[String], _: &[String]) -> Result<()> { unimplemented!() }
    async fn sync_delete_chat(&self, _: &str) -> Result<()> { unimplemented!() }
    async fn set_ephemeral(&self, _: &str, _: i64) -> Result<()> { unimplemented!() }
    async fn set_blocked(&self, _: &str, _: bool) -> Result<()> { unimplemented!() }
    async fn watch_presence(&self, _: &str) -> Result<()> { unimplemented!() }
    async fn typing(&self, _: &str, _: TypingState) -> Result<()> { unimplemented!() }
    async fn check_number(&self, _: &str) -> Result<Option<String>> { unimplemented!() }
    async fn sync_contact(&self, _: &str, _: &str, _: &str) -> Result<()> { unimplemented!() }
    async fn remove_contact(&self, _: &str) -> Result<()> { unimplemented!() }
    async fn photo_url(&self, _: &str, _: bool) -> Result<Option<String>> { unimplemented!() }
    async fn profile(&self, _: &str) -> Result<Profile> { unimplemented!() }
    async fn participants(&self, _: &str) -> Result<Vec<Participant>> { unimplemented!() }
    async fn create_group(&self, _: &str, _: &[String]) -> Result<String> { unimplemented!() }
    async fn update_participants(&self, _: &str, _: &[String], _: ParticipantAction) -> Result<Vec<ParticipantResult>> { unimplemented!() }
    async fn update_group_info(&self, _: &str, _: GroupInfo) -> Result<()> { unimplemented!() }
    async fn set_group_photo(&self, _: &str, _: Option<Vec<u8>>) -> Result<()> { unimplemented!() }
    async fn leave_group(&self, _: &str) -> Result<()> { unimplemented!() }
    async fn accept_invite(&self, _: &str, _: &str) -> Result<String> { unimplemented!() }
    async fn business_labels(&self) -> Result<LabelsFound> { unimplemented!() }
    async fn business_quick_replies(&self) -> Result<Vec<QuickReply>> { unimplemented!() }
}

/// `None`: o cliente desligado de verdade.
pub(crate) async fn server(name: &str, wa: Option<Arc<dyn WaClient>>) -> (Running, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("inbox-grupo-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // `wa_disabled` só evita a IA e a conexão; as rotas olham o `enabled()` do cliente falso.
    let cfg = Config { port: 0, data_dir: dir.clone(), dist_dir: dir.join("dist"), wa_disabled: true, mcp_entry: None, mcp_file: dir.join("mcp.json"), audio: None, camera: None, lock: None, chat_lock: None };
    let running = start_with(cfg, wa).await.unwrap();
    for jid in [GROUP, PERSON] {
        running.state.store.ensure_chat(&jid.replace("%40", "@"), &ChatInit::default()).unwrap();
    }
    (running, dir)
}

async fn call(port: u16, method: &str, chat: &str, action: &str, body: &str) -> (u16, serde_json::Value) {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let req = format!(
        "{method} /api/chats/{chat}/{action} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status = text.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let json = text.split_once("\r\n\r\n").and_then(|(_, b)| serde_json::from_str(b).ok()).unwrap_or_default();
    (status, json)
}

#[tokio::test]
async fn link_e_permissoes_chegam_ao_whatsapp() {
    let wa = Arc::new(FakeWa::default());
    let (running, dir) = server("ok", Some(wa.clone())).await;
    let p = running.port;
    let (status, body) = call(p, "GET", GROUP, "invite-link", "").await;
    assert_eq!((status, body["link"].as_str()), (200, Some("https://chat.whatsapp.com/ATUAL")));
    let (status, body) = call(p, "POST", GROUP, "invite-link/reset", "{}").await;
    assert_eq!((status, body["link"].as_str()), (200, Some("https://chat.whatsapp.com/NOVO")));
    for body in [r#"{"editInfo":"admins"}"#, r#"{"sendMessages":"all"}"#, r#"{"addMembers":"admins"}"#, r#"{"approval":true}"#] {
        assert_eq!(call(p, "POST", GROUP, "group-settings", body).await.0, 200, "{body}");
    }
    for body in ["{}", r#"{"editInfo":"ninguem"}"#, r#"{"approval":"sim"}"#] {
        assert_eq!(call(p, "POST", GROUP, "group-settings", body).await.0, 400, "{body}");
    }
    let jid = "120363000000000001@g.us";
    assert_eq!(
        *wa.calls.lock().unwrap(),
        [
            format!("invite_link {jid} false"),
            format!("invite_link {jid} true"),
            "EditInfo(Admins)".into(),
            "SendMessages(All)".into(),
            "AddMembers(Admins)".into(),
            "Approval(true)".into(),
        ]
    );
    running.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn nao_grupo_400_e_recusa_do_whatsapp_vira_erro() {
    let wa = Arc::new(FakeWa { fail: true, ..Default::default() });
    let (running, dir) = server("erro", Some(wa.clone())).await;
    let p = running.port;
    let routes = [("GET", "invite-link", ""), ("POST", "invite-link/reset", "{}"), ("POST", "group-settings", r#"{"approval":true}"#)];
    for (method, action, body) in routes {
        assert_eq!(call(p, method, PERSON, action, body).await.0, 400, "{action}");
    }
    assert!(wa.calls.lock().unwrap().is_empty(), "não-grupo não chega ao WhatsApp");
    for (method, action, body) in routes {
        let (status, json) = call(p, method, GROUP, action, body).await;
        assert_eq!((status, json["error"].as_str()), (500, Some("not-authorized")), "{action}");
    }
    running.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// WA_DISABLED=1: erro tratado, com a mensagem de sempre.
#[tokio::test]
async fn whatsapp_desligado_responde_erro() {
    let (running, dir) = server("desligado", None).await;
    let (status, json) = call(running.port, "GET", GROUP, "invite-link", "").await;
    assert_eq!((status, json["error"].as_str()), (500, Some(WA_STARTING_ERROR)));
    running.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
