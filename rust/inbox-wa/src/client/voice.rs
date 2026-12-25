//! Chamadas de voz no cliente real: cola entre os eventos e a `voip()` da biblioteca, o gerenciador
//! (`crate::calls`) e o áudio do aparelho. O registro no chat continua com `Core::on_call`.

use inbox_core::calls::{Call, CallDirection, CallFailure, CallPhase, EndReason};
use inbox_core::call_audio::Tone;
use whatsapp_rust::voip::{CallHandle, KeyframeUrgency};
use whatsapp_rust::wacore::types::call::{CallAction, IncomingCall};

use super::*;
use crate::calls::{EarlyEnd, Ended, Step, device_reject, end_of_reject, end_of_terminate, open_ports, step_of_event};
use crate::video::{NoCamera, VideoIn};

fn call_ev(id: &str, from: &str, status: CallStatus) -> CallEv {
    CallEv { id: id.to_owned(), from: from.to_owned(), caller_pn: None, group_jid: None, is_group: false, is_video: false, offline: false, at_secs: None, status }
}

impl Inner {
    fn emit_call(&self, call: &Call) {
        self.core.emit(WaEvent::Call(Box::new(call.clone())));
    }

    /// Grava a chamada no chat; falha só vai para o diagnóstico (a tela já seguiu).
    pub(super) fn record_call(&self, ev: &CallEv) {
        if let Err(e) = self.core.on_call(ev) {
            self.core.diag(format!("não consegui registrar a chamada no chat: {e:#}"));
        }
    }

    fn peer_name(&self, chat_jid: &str) -> Option<String> {
        self.store().get_chat(chat_jid).ok().flatten().map(|c| c.name).filter(|n| !n.is_empty())
    }

    /// Termina a chamada `id` aqui: para o toque, solta o áudio e avisa a tela. `None` se já tinha acabado.
    /// Grava o fim no chat quando o `on_call` ainda conhece a chamada (o sinal do outro lado, se veio,
    /// já gravou e a esqueceu).
    fn voice_end(&self, id: &str, reason: Option<EndReason>) -> Option<Ended> {
        let ended = self.calls.end(id, reason)?;
        self.calls.audio().ring(None);
        self.emit_call(&ended.call);
        let known = self.core.calls().contains_key(id);
        let status = match (ended.call.direction, ended.call.end_reason) {
            _ if !known => None,
            (CallDirection::Out, Some(EndReason::Rejected)) => Some(CallStatus::Reject),
            (CallDirection::Out, _) => Some(CallStatus::Terminate),
            // Cenário 7: "chamada de voz · mm:ss".
            (CallDirection::In, _) if ended.was_active => Some(CallStatus::Terminate),
            // Cenário 3, e atendida que caiu antes de conectar: "chamada perdida" no lugar de "atenda no celular".
            (CallDirection::In, Some(EndReason::Rejected | EndReason::Hangup | EndReason::Failed)) => Some(CallStatus::Timeout),
            _ => None,
        };
        if let Some(status) = status {
            self.record_call(&call_ev(id, &ended.call.peer, status));
        }
        Some(ended)
    }

    /// Fim que veio de fora (sinal do outro lado, falha de mídia): se foi falha, avisa o outro lado também.
    fn voice_ended_remotely(self: &Arc<Self>, id: &str, reason: Option<EndReason>) {
        let Some(ended) = self.voice_end(id, reason) else { return };
        if ended.call.end_reason == Some(EndReason::Failed) {
            if let Some(h) = ended.handle {
                self.spawn(async move {
                    let _ = h.terminate().await;
                });
            }
        }
    }

    /// A conexão caiu ou a sessão acabou: a chamada atual não tem mais como seguir. Encerra com falha,
    /// para o toque e avisa a tela (e tenta avisar o outro lado, se ainda houver cliente).
    pub(super) fn voice_connection_lost(self: &Arc<Self>) {
        if let Some(call) = self.calls.current() {
            self.voice_ended_remotely(&call.id, Some(EndReason::Failed));
        }
    }

    // ---- eventos da biblioteca

    /// Sinal que não passa adiante: recusa de um aparelho só (a chamada segue nos outros) ou fim da
    /// chamada que está sendo discada, antes de ela ter id (o `voice_dial` aplica e grava no chat).
    pub(super) fn voice_swallow(&self, c: &IncomingCall) -> bool {
        let (id, end) = match &c.action {
            CallAction::Reject { reason, .. } if device_reject(reason.as_deref()) => return true,
            CallAction::Reject { call_id, .. } => (call_id, EarlyEnd::Reject),
            CallAction::Terminate { call_id, reason, .. } => (call_id, EarlyEnd::Terminate(reason.clone())),
            _ => return false,
        };
        // Recebida que o chat já conhece (ex.: 2ª oferta recusada durante a discagem) segue o caminho normal.
        let incoming = self.core.calls().get(id).is_some_and(|k| !k.outgoing);
        !incoming && self.calls.stash_early_end(id, end)
    }

    /// Oferta, atendimento, recusa e fim de uma chamada (depois de `Core::on_call` registrar no chat).
    pub(super) fn voice_signal(self: &Arc<Self>, c: &IncomingCall) {
        match &c.action {
            CallAction::Offer { call_id, call_creator, caller_pn, is_video, group_jid, .. } => {
                // Grupo, e vídeo com a opção desligada: seguem só no registro do chat e tocando no celular.
                if c.offline || group_jid.is_some() || (*is_video && !self.store().video_calls()) {
                    return;
                }
                self.voice_offer(c, call_id, &s(call_creator), caller_pn.as_ref().map(s), *is_video);
            }
            CallAction::Accept { call_id, .. } => match self.calls.phase_of(call_id) {
                Some(CallPhase::Ringing) => self.voice_ended_remotely(call_id, Some(EndReason::Elsewhere)),
                Some(CallPhase::Calling) => {
                    if let Some(call) = self.calls.set_phase(call_id, CallPhase::Connecting) {
                        self.calls.audio().ring(None);
                        self.emit_call(&call);
                    }
                }
                _ => {}
            },
            CallAction::Reject { call_id, .. } => {
                if let Some(call) = self.calls.current().filter(|k| &k.id == call_id) {
                    self.voice_ended_remotely(call_id, Some(end_of_reject(&call)));
                }
            }
            CallAction::Terminate { call_id, reason, .. } => {
                if let Some(call) = self.calls.current().filter(|k| &k.id == call_id) {
                    self.voice_ended_remotely(call_id, Some(end_of_terminate(reason.as_deref(), &call)));
                }
            }
            _ => {}
        }
    }

    fn voice_offer(self: &Arc<Self>, c: &IncomingCall, id: &str, creator: &str, caller_pn: Option<String>, video: bool) {
        let chat_jid = self.core.canonical(creator, caller_pn.as_deref()).unwrap_or_else(|_| creator.to_owned());
        let call = Call {
            id: id.to_owned(),
            peer: creator.to_owned(),
            name: self.peer_name(&chat_jid),
            chat_jid,
            direction: CallDirection::In,
            state: CallPhase::Ringing,
            muted: false,
            started_at: None,
            end_reason: None,
            video,
            peer_camera_off: false,
        };
        match self.calls.begin_incoming(call, c.clone()) {
            Ok(call) => {
                self.calls.audio().ring(Some(Tone::Incoming));
                self.emit_call(&call);
            }
            Err(_) => {
                // Segunda chamada com uma em andamento: recusa sozinha e registra como perdida (cenário 8).
                let me = self.clone();
                let (offer, id, from) = (c.clone(), id.to_owned(), creator.to_owned());
                self.spawn(async move {
                    if let Some(client) = me.client()
                        && let Err(e) = client.voip().reject(&offer).await
                    {
                        me.core.diag(format!("não consegui recusar a segunda chamada: {e}"));
                    }
                    me.record_call(&call_ev(&id, &from, CallStatus::Timeout));
                });
            }
        }
    }

    /// "Chamada perdida" que a biblioteca avisa à parte.
    pub(super) fn voice_missed(self: &Arc<Self>, id: &str) {
        if self.calls.phase_of(id) == Some(CallPhase::Ringing) {
            self.voice_ended_remotely(id, Some(EndReason::Missed));
        }
    }

    /// Atendida ou recusada em outro aparelho da conta.
    pub(super) fn voice_elsewhere(self: &Arc<Self>, id: &str) {
        if self.calls.phase_of(id) == Some(CallPhase::Ringing) {
            self.voice_ended_remotely(id, Some(EndReason::Elsewhere));
        }
    }

    fn voice_watch(self: &Arc<Self>, id: String, handle: CallHandle) {
        let me = self.clone();
        self.spawn(async move {
            if let Some(mut events) = handle.take_events() {
                while let Ok(ev) = events.recv().await {
                    match step_of_event(&ev) {
                        Step::Connected => me.voice_connected(&id),
                        Step::End(reason) => {
                            me.voice_ended_remotely(&id, reason);
                            return;
                        }
                        Step::PeerCamera(on) => {
                            if let Some(call) = me.calls.set_peer_camera(&id, on) {
                                me.emit_call(&call);
                            }
                        }
                        Step::Ignore => {}
                    }
                }
            }
            handle.wait_ended().await;
            me.voice_ended_remotely(&id, None);
        });
    }

    fn voice_connected(&self, id: &str) {
        let now = now_ms();
        if let Some(call) = self.calls.connect(id, now) {
            self.calls.audio().ring(None);
            if let Some(k) = self.core.calls().get_mut(id) {
                k.accepted_at = Some(now);
            }
            self.emit_call(&call);
        }
    }

    // ---- ações da tela

    pub(super) async fn voice_dial(self: &Arc<Self>, jid: &str) -> Result<Call> {
        let client = self.ready()?;
        if is_group(jid) {
            return Err(CallFailure::Group.into());
        }
        if !is_conversation(jid) {
            return Err(CallFailure::InvalidJid.into());
        }
        let peer = jid_of(jid).map_err(|_| CallFailure::InvalidJid)?;
        // Solto sem `finish_dial` (erro ou pedido HTTP cancelado), libera a vaga.
        let dialing = self.calls.begin_dial()?;
        let (mic, speaker, guard) = open_ports(&**self.calls.audio())?;
        let handle = client.voip().call(&peer).audio(mic, speaker).start().await.map_err(|e| anyhow!("Não consegui ligar: {e}"))?;
        let id = handle.call_id().to_owned();
        let call = Call {
            id: id.clone(),
            peer: jid.to_owned(),
            chat_jid: jid.to_owned(),
            name: self.peer_name(jid),
            direction: CallDirection::Out,
            state: CallPhase::Calling,
            muted: false,
            started_at: None,
            end_reason: None,
            video: false,
            peer_camera_off: false,
        };
        self.core.dial_call(&id, jid);
        // Toque e aviso antes de a chamada ocupar a vaga: um fim que chegue depois sai depois deles.
        self.calls.audio().ring(Some(Tone::Ringback));
        self.emit_call(&call);
        let early = self.calls.finish_dial(dialing, call.clone(), handle.clone(), guard);
        self.voice_watch(id.clone(), handle);
        if let Some(end) = early {
            let reason = match end {
                EarlyEnd::Reject => end_of_reject(&call),
                EarlyEnd::Terminate(r) => end_of_terminate(r.as_deref(), &call),
            };
            if let Some(ended) = self.voice_end(&id, Some(reason)) {
                return Ok(ended.call);
            }
        }
        Ok(call)
    }

    /// Prepara o vídeo que vai chegar. Se não abrir, a chamada segue só com voz.
    fn incoming_video(&self, call: &Call, open: impl FnOnce() -> Result<VideoIn>) -> Option<VideoIn> {
        if !call.video {
            return None;
        }
        open()
            .inspect_err(|e| {
                self.core.diag(format!("chamada sem vídeo, o decodificador não abriu: {e:#}"));
                if let Some(call) = self.calls.voice_only(&call.id) {
                    self.emit_call(&call);
                }
            })
            .ok()
    }

    pub(super) async fn voice_accept(self: &Arc<Self>, id: &str) -> Result<Call> {
        let client = self.ready()?;
        let incoming = self.calls.pending_offer(id)?;
        let connecting = self.calls.set_phase(id, CallPhase::Connecting).ok_or(CallFailure::NotFound)?;
        self.calls.audio().ring(None);
        self.emit_call(&connecting);
        let on_air = Arc::new(OnceLock::<CallHandle>::new());
        let peer = on_air.clone();
        let video = self.incoming_video(&connecting, || {
            VideoIn::open(move || {
                // Antes de o `start()` devolver a chamada não há a quem pedir; o pedido se repete.
                if let Some(call) = peer.get() {
                    call.request_peer_keyframe(KeyframeUrgency::Immediate);
                }
            })
        });
        let started: Result<(CallHandle, Box<dyn Send>)> = async {
            let (mic, speaker, guard) = open_ports(&**self.calls.audio())?;
            let voip = client.voip();
            let answer = voip.accept(&incoming).audio(mic, speaker);
            let answer = if let Some(v) = &video { answer.video(NoCamera, v.sink()) } else { answer };
            let handle = answer.start().await.map_err(|e| anyhow!("Não consegui atender: {e}"))?;
            Ok((handle, guard))
        }
        .await;
        match started {
            Ok((handle, guard)) => {
                let _ = on_air.set(handle.clone());
                if !self.calls.attach(id, handle.clone(), guard, video) {
                    // Encerrada durante `Connecting`: o `start()` terminou tarde; derruba o que subiu e devolve o estado final.
                    let _ = handle.terminate().await;
                    return Ok(Call { state: CallPhase::Ended, end_reason: Some(EndReason::Hangup), ..connecting });
                }
                // Mudo pedido enquanto o `start()` corria (ainda sem handle): vale antes de a mídia subir.
                if self.calls.current().is_some_and(|k| k.id == id && k.muted)
                    && let Err(e) = handle.set_muted(true).await
                {
                    self.core.diag(format!("não consegui fechar o microfone ao atender: {e}"));
                }
                self.voice_watch(id.to_owned(), handle);
                Ok(self.calls.current().filter(|k| k.id == id).unwrap_or(connecting))
            }
            Err(e) => {
                if self.voice_end(id, Some(EndReason::Failed)).is_some() {
                    let _ = client.voip().reject(&incoming).await;
                }
                Err(e)
            }
        }
    }

    pub(super) async fn voice_reject(self: &Arc<Self>, id: &str) -> Result<Call> {
        let client = self.ready()?;
        let incoming = self.calls.pending_offer(id)?;
        // Cenário 3: o `voice_end` grava a "chamada perdida" que já existe no chat.
        let ended = self.voice_end(id, Some(EndReason::Rejected)).ok_or(CallFailure::NotFound)?;
        if let Err(e) = client.voip().reject(&incoming).await {
            self.core.diag(format!("não consegui recusar a chamada: {e}"));
        }
        Ok(ended.call)
    }

    pub(super) async fn voice_hangup(self: &Arc<Self>, id: &str) -> Result<Call> {
        let ended = self.voice_end(id, Some(EndReason::Hangup)).ok_or(CallFailure::NotFound)?;
        match (&ended.handle, &ended.incoming) {
            (Some(h), _) => {
                let _ = h.terminate().await;
            }
            (None, Some(offer)) => {
                if let Some(client) = self.client() {
                    let _ = client.voip().reject(offer).await;
                }
            }
            _ => {}
        }
        Ok(ended.call)
    }

    pub(super) async fn voice_mute(self: &Arc<Self>, id: &str, muted: bool) -> Result<Call> {
        self.ready()?;
        match self.calls.handle(id) {
            Some(handle) => handle.set_muted(muted).await.map_err(|e| anyhow!("Não consegui mudar o microfone: {e}"))?,
            // Atendendo, o handle ainda não existe: o pedido fica na chamada e `voice_accept` o aplica.
            None if self.calls.phase_of(id) == Some(CallPhase::Connecting) => {}
            None => return Err(CallFailure::NotFound.into()),
        }
        let call = self.calls.set_muted(id, muted).ok_or(CallFailure::NotFound)?;
        self.emit_call(&call);
        Ok(call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inbox_core::call_audio::{AudioDevice, CallAudio, CallAudioPorts, NullAudio};

    /// Anota os toques.
    #[derive(Default)]
    struct Rings(Mutex<Vec<Option<Tone>>>);

    impl CallAudio for Rings {
        fn open(&self) -> Result<CallAudioPorts> {
            NullAudio.open()
        }
        fn ring(&self, tone: Option<Tone>) {
            self.0.lock().unwrap().push(tone);
        }
        fn devices(&self) -> Vec<AudioDevice> {
            Vec::new()
        }
        fn set_device(&self, _: Option<&str>) -> Result<()> {
            Ok(())
        }
        fn device(&self) -> Option<String> {
            None
        }
    }

    fn rig(name: &str, prefs: Option<&str>) -> (WhatsApp, Arc<Rings>) {
        let dir = std::env::temp_dir().join(format!("inbox-video-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(Store::open(dir.join("t.db").to_str().unwrap()).unwrap());
        store.set_setting("prefs", prefs).unwrap();
        let rings = Arc::new(Rings::default());
        (WhatsApp::with_audio(store, dir, rings.clone()), rings)
    }

    fn offer(is_video: bool, group: Option<&str>) -> IncomingCall {
        let from = "5521999999999@s.whatsapp.net";
        IncomingCall::builder()
            .from(from.parse().unwrap())
            .stanza_id("s1".to_owned())
            .offline(false)
            .action(CallAction::Offer {
                call_id: "A1".into(),
                call_creator: from.parse().unwrap(),
                caller_pn: None,
                caller_country_code: None,
                device_class: None,
                joinable: false,
                is_video,
                audio: Vec::new(),
                group_jid: group.map(|g| g.parse().unwrap()),
            })
            .build()
    }

    const ON: Option<&str> = Some(r#"{"videoCalls":true}"#);

    #[test]
    fn oferta_de_video_com_a_opcao_desligada_nao_faz_nada() {
        for (name, prefs) in [("padrao", None), ("desligada", Some(r#"{"videoCalls":false}"#))] {
            let (wa, rings) = rig(name, prefs);
            let mut events = wa.subscribe();
            wa.0.voice_signal(&offer(true, None));
            assert!(wa.current_call().is_none() && rings.0.lock().unwrap().is_empty() && events.try_recv().is_err());
            // A de voz segue tocando.
            wa.0.voice_signal(&offer(false, None));
            assert!(!wa.current_call().unwrap().video);
            assert_eq!(*rings.0.lock().unwrap(), [Some(Tone::Incoming)]);
        }
    }

    #[test]
    fn oferta_de_video_com_a_opcao_ligada_toca() {
        let (wa, rings) = rig("ligada", ON);
        let mut events = wa.subscribe();
        wa.0.voice_signal(&offer(true, Some("120363000000000000@g.us")));
        assert!(wa.current_call().is_none(), "grupo continua fora");
        wa.0.voice_signal(&offer(true, None));
        let call = wa.current_call().unwrap();
        assert!(call.video && call.state == CallPhase::Ringing);
        assert_eq!(*rings.0.lock().unwrap(), [Some(Tone::Incoming)]);
        assert!(matches!(events.try_recv(), Ok(WaEvent::Call(c)) if *c == call));
        assert!(wa.call_video().is_none(), "tocando ainda não há imagem");
    }

    #[test]
    fn decodificador_que_nao_abre_deixa_a_chamada_so_com_voz() {
        let (wa, _) = rig("falha", ON);
        wa.0.voice_signal(&offer(true, None));
        let call = wa.current_call().unwrap();
        assert!(wa.0.incoming_video(&call, || VideoIn::open(|| {})).is_some());
        let mut events = wa.subscribe();
        assert!(wa.0.incoming_video(&call, || bail!("sem memória")).is_none());
        let after = wa.current_call().unwrap();
        assert_eq!(after, Call { video: false, ..call });
        assert!(matches!(events.try_recv(), Ok(WaEvent::Diag(_))));
        assert!(matches!(events.try_recv(), Ok(WaEvent::Call(c)) if *c == after));
    }
}
