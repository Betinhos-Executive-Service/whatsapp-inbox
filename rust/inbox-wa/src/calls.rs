//! Chamadas de voz: estado da (única) chamada em curso e o mapeamento do que a biblioteca avisa para
//! o objeto `Call` do contrato (`docs/features/chamadas-voz-video/contrato.md`).
//!
//! Aqui não há rede nem áudio de verdade: só a máquina de estados, sob um `Mutex`, e funções puras
//! de mapeamento. A cola com o cliente do WhatsApp fica em `client.rs`.

use std::sync::{Arc, Mutex, MutexGuard};

use inbox_core::call_audio::{CallAudio, CallAudioPorts};
use inbox_core::call_video::Frames;
use inbox_core::calls::{Call, CallFailure, CallPhase, EndReason};
use whatsapp_rust::voip::{CallEvent, CallHandle};
use whatsapp_rust::wacore::types::call::{IncomingCall, VideoState};
use whatsapp_rust::wacore::voip_control::MediaCloseReason;

use crate::video::VideoIn;

/// Microfone da chamada visto pela biblioteca.
pub struct Mic(pub inbox_core::call_audio::async_channel::Receiver<Vec<i16>>);

impl whatsapp_rust::voip::AudioSource for Mic {
    fn frames(&self) -> inbox_core::call_audio::async_channel::Receiver<Vec<i16>> {
        self.0.clone()
    }
}

/// Alto-falante da chamada visto pela biblioteca.
pub struct Speaker(pub inbox_core::call_audio::async_channel::Sender<Vec<i16>>);

impl whatsapp_rust::voip::AudioSink for Speaker {
    fn playout(&self) -> inbox_core::call_audio::async_channel::Sender<Vec<i16>> {
        self.0.clone()
    }
}

/// O que um evento de mídia da biblioteca muda na chamada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A mídia subiu: a chamada está ativa.
    Connected,
    /// Terminou; `None` deixa o motivo para a fase em que a chamada estava.
    End(Option<EndReason>),
    /// O outro lado ligou (`true`) ou desligou a câmera.
    PeerCamera(bool),
    Ignore,
}

/// Evento de mídia da biblioteca → passo da chamada.
pub fn step_of_event(ev: &CallEvent) -> Step {
    match ev {
        CallEvent::MediaConnected => Step::Connected,
        CallEvent::RelayAllocateFailed(_) | CallEvent::RelayAllocateTimedOut | CallEvent::MediaSetupFailed(_) | CallEvent::RelayReconnectTimedOut => {
            Step::End(Some(EndReason::Failed))
        }
        CallEvent::Closed(MediaCloseReason::Local) => Step::End(None),
        CallEvent::Closed(_) => Step::End(Some(EndReason::Failed)),
        // Os demais estados são do pedido de trocar voz por vídeo, que não muda a imagem de agora.
        CallEvent::PeerVideoStateChanged { state: VideoState::Enabled, .. } => Step::PeerCamera(true),
        CallEvent::PeerVideoStateChanged { state: VideoState::Disabled | VideoState::Paused | VideoState::Stopped, .. } => Step::PeerCamera(false),
        _ => Step::Ignore,
    }
}

/// Motivo do `<terminate>` recebido: o outro lado desligou, desistiu, ou outro aparelho da conta resolveu.
pub fn end_of_terminate(reason: Option<&str>, call: &Call) -> EndReason {
    match reason {
        Some("accepted_elsewhere" | "rejected_elsewhere") => EndReason::Elsewhere,
        Some("busy") => EndReason::Busy,
        _ => default_end(call.state),
    }
}

/// `<reject>` de um aparelho só (`busy`: não atende chamada; `enc`: não decifrou a oferta): os
/// outros aparelhos seguem tocando e a biblioteca mantém a chamada, então não é fim.
pub fn device_reject(reason: Option<&str>) -> bool {
    matches!(reason, Some("busy" | "enc"))
}

/// Motivo do `<reject>` recebido (o de um aparelho só já foi filtrado por `device_reject`):
/// do outro lado numa chamada feita; de outro aparelho numa recebida.
pub fn end_of_reject(call: &Call) -> EndReason {
    if call.state == CallPhase::Ringing { EndReason::Elsewhere } else { EndReason::Rejected }
}

/// Motivo quando a biblioteca só diz "acabou", conforme a fase.
pub fn default_end(phase: CallPhase) -> EndReason {
    match phase {
        CallPhase::Active => EndReason::RemoteHangup,
        CallPhase::Connecting => EndReason::Failed,
        _ => EndReason::Missed,
    }
}

/// Uma chamada reservada: `incoming` (para atender ou recusar), `handle` (depois de atendida), a
/// guarda das portas de áudio e o vídeo que chega, soltos ao terminar.
struct Slot {
    call: Call,
    incoming: Option<IncomingCall>,
    handle: Option<CallHandle>,
    guard: Option<Box<dyn Send>>,
    video: Option<VideoIn>,
}

/// Fim do outro lado que chegou enquanto o `start()` ainda não devolveu o id da chamada feita.
pub enum EarlyEnd {
    Reject,
    Terminate(Option<String>),
}

#[derive(Default)]
struct State {
    slot: Option<Slot>,
    /// Ligando: o `start()` ainda não devolveu o id da chamada.
    dialing: bool,
    /// Fim guardado durante a discagem, para `finish_dial` aplicar.
    early: Option<(String, EarlyEnd)>,
}

/// Vaga reservada por `begin_dial`. Soltar sem `finish_dial` (falha ou pedido cancelado no meio) a libera.
pub struct Dialing<'a>(&'a Calls);

impl Drop for Dialing<'_> {
    fn drop(&mut self) {
        let mut st = self.0.lock();
        st.dialing = false;
        st.early = None;
    }
}

/// O que sobra de uma chamada que terminou: o objeto final e o que precisa ser solto/avisado.
pub struct Ended {
    pub call: Call,
    pub incoming: Option<IncomingCall>,
    pub handle: Option<CallHandle>,
    /// Estava ativa (a conversa tem duração a registrar).
    pub was_active: bool,
}

/// Gerenciador de chamada: uma por vez.
pub struct Calls {
    audio: Arc<dyn CallAudio>,
    state: Mutex<State>,
}

impl Calls {
    pub fn new(audio: Arc<dyn CallAudio>) -> Self {
        Self { audio, state: Mutex::default() }
    }

    pub fn audio(&self) -> &Arc<dyn CallAudio> {
        &self.audio
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn current(&self) -> Option<Call> {
        self.lock().slot.as_ref().map(|s| s.call.clone())
    }

    /// Reserva a vaga de uma chamada feita; `Busy` se já há uma (ou outra está discando).
    pub fn begin_dial(&self) -> Result<Dialing<'_>, CallFailure> {
        let mut st = self.lock();
        if st.slot.is_some() || st.dialing {
            return Err(CallFailure::Busy);
        }
        st.dialing = true;
        Ok(Dialing(self))
    }

    /// Guarda um fim que chegou durante a discagem (a chamada ainda não tem id aqui). `false` se não está discando.
    pub fn stash_early_end(&self, id: &str, end: EarlyEnd) -> bool {
        let mut st = self.lock();
        if !st.dialing {
            return false;
        }
        st.early = Some((id.to_owned(), end));
        true
    }

    /// A discagem funcionou: a chamada passa a existir (`Calling`) com o seu id. Devolve o fim que
    /// chegou antes, se era desta chamada.
    pub fn finish_dial(&self, dialing: Dialing<'_>, call: Call, handle: CallHandle, guard: Box<dyn Send>) -> Option<EarlyEnd> {
        let mut st = self.lock();
        st.dialing = false;
        let early = st.early.take().filter(|(id, _)| *id == call.id).map(|(_, end)| end);
        st.slot = Some(Slot { call, incoming: None, handle: Some(handle), guard: Some(guard), video: None });
        drop(st);
        // A vaga já virou a chamada: o `Drop` não pode mais mexer nela.
        std::mem::forget(dialing);
        early
    }

    /// Oferta recebida: ocupa a vaga, ou `Busy` se já há chamada (a oferta deve ser recusada).
    pub fn begin_incoming(&self, call: Call, incoming: IncomingCall) -> Result<Call, CallFailure> {
        let mut st = self.lock();
        if st.slot.is_some() || st.dialing {
            return Err(CallFailure::Busy);
        }
        let out = call.clone();
        st.slot = Some(Slot { call, incoming: Some(incoming), handle: None, guard: None, video: None });
        Ok(out)
    }

    /// A oferta pendente da chamada `id`, só enquanto toca.
    pub fn pending_offer(&self, id: &str) -> Result<IncomingCall, CallFailure> {
        match &self.lock().slot {
            Some(s) if s.call.id == id && s.call.state == CallPhase::Ringing => s.incoming.clone().ok_or(CallFailure::NotFound),
            _ => Err(CallFailure::NotFound),
        }
    }

    /// Fase da chamada `id`, se ainda é a atual.
    pub fn phase_of(&self, id: &str) -> Option<CallPhase> {
        self.lock().slot.as_ref().filter(|s| s.call.id == id).map(|s| s.call.state)
    }

    /// Muda a fase (`Connecting`) da chamada atual; devolve o objeto novo se mudou.
    pub fn set_phase(&self, id: &str, phase: CallPhase) -> Option<Call> {
        let mut st = self.lock();
        let s = st.slot.as_mut().filter(|s| s.call.id == id)?;
        if s.call.state == phase {
            return None;
        }
        s.call.state = phase;
        Some(s.call.clone())
    }

    /// A atendida passa a ter o `CallHandle`, a guarda das portas de áudio e o vídeo.
    /// `false` se a chamada já acabou (ex.: a pessoa encerrou durante `Connecting`): quem chamou deve
    /// derrubar o `handle` e não abrir o acompanhamento.
    pub fn attach(&self, id: &str, handle: CallHandle, guard: Box<dyn Send>, video: Option<VideoIn>) -> bool {
        match self.lock().slot.as_mut().filter(|s| s.call.id == id) {
            Some(s) => {
                s.handle = Some(handle);
                s.guard = Some(guard);
                s.video = video;
                true
            }
            None => false,
        }
    }

    /// As imagens da chamada atual, se ela recebe vídeo.
    pub fn video(&self) -> Option<Frames> {
        self.lock().slot.as_ref()?.video.as_ref().map(VideoIn::frames)
    }

    /// Não deu para receber o vídeo: a chamada `id` segue só com voz.
    pub fn voice_only(&self, id: &str) -> Option<Call> {
        let mut st = self.lock();
        let s = st.slot.as_mut().filter(|s| s.call.id == id)?;
        s.call.video = false;
        Some(s.call.clone())
    }

    /// A câmera do outro lado na chamada de vídeo `id`; devolve o objeto novo se mudou.
    pub fn set_peer_camera(&self, id: &str, on: bool) -> Option<Call> {
        let mut st = self.lock();
        let s = st.slot.as_mut().filter(|s| s.call.id == id && s.call.video)?;
        if s.call.peer_camera_off == !on {
            return None;
        }
        s.call.peer_camera_off = !on;
        Some(s.call.clone())
    }

    /// O `CallHandle` da chamada atual.
    pub fn handle(&self, id: &str) -> Option<CallHandle> {
        self.lock().slot.as_ref().filter(|s| s.call.id == id).and_then(|s| s.handle.clone())
    }

    /// A mídia subiu: `Active` com `startedAt`. Só sai de `Calling` ou `Connecting`.
    pub fn connect(&self, id: &str, now_ms: i64) -> Option<Call> {
        let mut st = self.lock();
        let s = st.slot.as_mut().filter(|s| s.call.id == id)?;
        if !matches!(s.call.state, CallPhase::Calling | CallPhase::Connecting) {
            return None;
        }
        s.call.state = CallPhase::Active;
        s.call.started_at = Some(now_ms);
        Some(s.call.clone())
    }

    pub fn set_muted(&self, id: &str, muted: bool) -> Option<Call> {
        let mut st = self.lock();
        let s = st.slot.as_mut().filter(|s| s.call.id == id)?;
        s.call.muted = muted;
        Some(s.call.clone())
    }

    /// Termina a chamada `id` (se for a atual): `Ended` com o motivo (`None` = pela fase), solta a
    /// guarda das portas de áudio e o vídeo e libera a vaga.
    pub fn end(&self, id: &str, reason: Option<EndReason>) -> Option<Ended> {
        let mut st = self.lock();
        if st.slot.as_ref().is_none_or(|s| s.call.id != id) {
            return None;
        }
        let Slot { mut call, incoming, handle, guard, video } = st.slot.take()?;
        drop(st);
        let was_active = call.state == CallPhase::Active;
        call.end_reason = Some(reason.unwrap_or_else(|| default_end(call.state)));
        call.state = CallPhase::Ended;
        drop((guard, video));
        Some(Ended { call, incoming, handle, was_active })
    }
}

/// Abre o áudio da chamada e o separa nos dois lados que a biblioteca entende.
pub fn open_ports(audio: &dyn CallAudio) -> anyhow::Result<(Mic, Speaker, Box<dyn Send>)> {
    let CallAudioPorts { mic, speaker, guard } = audio.open()?;
    Ok((Mic(mic), Speaker(speaker), guard))
}

#[cfg(test)]
mod tests {
    use super::*;
    use inbox_core::call_audio::NullAudio;
    use inbox_core::calls::CallDirection;

    fn call(id: &str, state: CallPhase, direction: CallDirection) -> Call {
        Call {
            id: id.into(),
            peer: "5521999999999@s.whatsapp.net".into(),
            chat_jid: "5521999999999@s.whatsapp.net".into(),
            name: None,
            direction,
            state,
            muted: false,
            started_at: None,
            end_reason: None,
            video: false,
            peer_camera_off: false,
        }
    }

    fn calls() -> Calls {
        Calls::new(Arc::new(NullAudio))
    }

    fn offer() -> IncomingCall {
        IncomingCall::builder()
            .from("5521999999999@s.whatsapp.net".parse().unwrap())
            .stanza_id("s1".to_owned())
            .offline(false)
            .action(whatsapp_rust::wacore::types::call::CallAction::Offer {
                call_id: "A1".into(),
                call_creator: "5521999999999@s.whatsapp.net".parse().unwrap(),
                caller_pn: None,
                caller_country_code: None,
                device_class: None,
                joinable: false,
                is_video: false,
                audio: Vec::new(),
                group_jid: None,
            })
            .build()
    }

    #[test]
    fn segunda_oferta_e_recusada() {
        let c = calls();
        assert!(c.begin_incoming(call("A1", CallPhase::Ringing, CallDirection::In), offer()).is_ok());
        assert_eq!(c.begin_incoming(call("B2", CallPhase::Ringing, CallDirection::In), offer()).err(), Some(CallFailure::Busy));
        // A primeira segue intacta.
        assert_eq!(c.current().map(|x| x.id), Some("A1".to_owned()));
        // Depois que acaba, a vaga volta.
        assert!(c.end("A1", Some(EndReason::Rejected)).is_some());
        assert!(c.begin_incoming(call("B2", CallPhase::Ringing, CallDirection::In), offer()).is_ok());
    }

    #[test]
    fn discando_ocupa_a_vaga() {
        let c = calls();
        let dialing = c.begin_dial().unwrap();
        assert_eq!(c.begin_dial().err(), Some(CallFailure::Busy));
        assert_eq!(c.begin_incoming(call("A1", CallPhase::Ringing, CallDirection::In), offer()).err(), Some(CallFailure::Busy));
        assert!(c.stash_early_end("A1", EarlyEnd::Reject));
        // Soltar sem `finish_dial` (falha ou pedido cancelado) libera a vaga e esquece o fim guardado.
        drop(dialing);
        assert!(!c.stash_early_end("A1", EarlyEnd::Reject));
        assert!(c.begin_dial().is_ok());
    }

    #[test]
    fn so_a_atual_muda_e_conecta() {
        let c = calls();
        c.begin_incoming(call("A1", CallPhase::Ringing, CallDirection::In), offer()).unwrap();
        assert!(c.pending_offer("A1").is_ok());
        assert_eq!(c.pending_offer("X").err(), Some(CallFailure::NotFound));
        // Tocando não conecta; só `Connecting` (ou `Calling`) vira ativa.
        assert!(c.connect("A1", 10).is_none());
        let connecting = c.set_phase("A1", CallPhase::Connecting).unwrap();
        assert_eq!(connecting.state, CallPhase::Connecting);
        assert!(c.pending_offer("A1").is_err());
        let active = c.connect("A1", 1234).unwrap();
        assert_eq!((active.state, active.started_at), (CallPhase::Active, Some(1234)));
        assert!(c.connect("A1", 99).is_none());
        assert!(c.set_muted("A1", true).unwrap().muted);
        assert!(c.set_muted("outra", true).is_none());
        let ended = c.end("A1", Some(EndReason::Hangup)).unwrap();
        assert!(ended.was_active);
        assert_eq!((ended.call.state, ended.call.end_reason), (CallPhase::Ended, Some(EndReason::Hangup)));
        assert!(c.current().is_none());
        assert!(c.end("A1", None).is_none());
    }

    #[test]
    fn fim_sem_motivo_usa_a_fase() {
        for (fase, motivo) in [
            (CallPhase::Ringing, EndReason::Missed),
            (CallPhase::Calling, EndReason::Missed),
            (CallPhase::Connecting, EndReason::Failed),
            (CallPhase::Active, EndReason::RemoteHangup),
        ] {
            let c = calls();
            c.begin_incoming(call("A1", fase, CallDirection::In), offer()).unwrap();
            assert_eq!(c.end("A1", None).unwrap().call.end_reason, Some(motivo), "{fase:?}");
        }
    }

    #[test]
    fn fim_da_chamada_fecha_o_video() {
        let c = calls();
        c.begin_incoming(call("A1", CallPhase::Active, CallDirection::In), offer()).unwrap();
        c.lock().slot.as_mut().unwrap().video = Some(VideoIn::open(|| {}).unwrap());
        let mut frames = c.video().unwrap();
        c.end("A1", None).unwrap();
        assert!(c.video().is_none());
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        assert!(rt.block_on(frames.changed()).is_err());
        // A seguinte não herda nada.
        c.begin_incoming(call("B2", CallPhase::Ringing, CallDirection::In), offer()).unwrap();
        assert!(c.video().is_none());
    }

    #[test]
    fn terminate_e_reject_do_outro_lado() {
        let tocando = call("A1", CallPhase::Ringing, CallDirection::In);
        let ativa = call("A1", CallPhase::Active, CallDirection::In);
        let chamando = call("A1", CallPhase::Calling, CallDirection::Out);
        assert_eq!(end_of_terminate(None, &tocando), EndReason::Missed);
        assert_eq!(end_of_terminate(Some("timeout"), &tocando), EndReason::Missed);
        assert_eq!(end_of_terminate(Some("accepted_elsewhere"), &tocando), EndReason::Elsewhere);
        assert_eq!(end_of_terminate(Some("rejected_elsewhere"), &tocando), EndReason::Elsewhere);
        assert_eq!(end_of_terminate(None, &ativa), EndReason::RemoteHangup);
        assert_eq!(end_of_terminate(Some("busy"), &chamando), EndReason::Busy);
        assert_eq!(end_of_reject(&chamando), EndReason::Rejected);
        assert_eq!(end_of_reject(&tocando), EndReason::Elsewhere);
        assert!(device_reject(Some("busy")) && device_reject(Some("enc")));
        assert!(!device_reject(None) && !device_reject(Some("declined")));
    }

    #[test]
    fn eventos_de_midia() {
        assert_eq!(step_of_event(&CallEvent::MediaConnected), Step::Connected);
        assert_eq!(step_of_event(&CallEvent::RelayAllocateFailed(401)), Step::End(Some(EndReason::Failed)));
        assert_eq!(step_of_event(&CallEvent::RelayAllocateTimedOut), Step::End(Some(EndReason::Failed)));
        assert_eq!(step_of_event(&CallEvent::MediaSetupFailed("x".into())), Step::End(Some(EndReason::Failed)));
        assert_eq!(step_of_event(&CallEvent::Closed(MediaCloseReason::Local)), Step::End(None));
        assert_eq!(step_of_event(&CallEvent::Closed(MediaCloseReason::RelayDisconnected)), Step::End(Some(EndReason::Failed)));
        assert_eq!(step_of_event(&CallEvent::Closed(MediaCloseReason::SendFailed("x".into()))), Step::End(Some(EndReason::Failed)));
        assert_eq!(step_of_event(&CallEvent::VideoKeyframeNeeded), Step::Ignore);
    }

    #[test]
    fn camera_do_outro_lado() {
        let estado = |state| CallEvent::PeerVideoStateChanged {
            source: "5521999999999@s.whatsapp.net".parse().unwrap(),
            call_creator: "5521999999999@s.whatsapp.net".parse().unwrap(),
            state,
            orientation: None,
            upgrade_token: None,
        };
        for (state, step) in [
            (VideoState::Enabled, Step::PeerCamera(true)),
            (VideoState::Disabled, Step::PeerCamera(false)),
            (VideoState::Paused, Step::PeerCamera(false)),
            (VideoState::Stopped, Step::PeerCamera(false)),
            (VideoState::UpgradeRequestV2, Step::Ignore),
        ] {
            assert_eq!(step_of_event(&estado(state)), step, "{state:?}");
        }
        let c = calls();
        c.begin_incoming(Call { video: true, ..call("A1", CallPhase::Active, CallDirection::In) }, offer()).unwrap();
        assert!(c.set_peer_camera("A1", true).is_none(), "já estava ligada");
        assert!(c.set_peer_camera("A1", false).unwrap().peer_camera_off);
        assert!(c.set_peer_camera("A1", false).is_none());
        assert!(!c.set_peer_camera("A1", true).unwrap().peer_camera_off);
        c.end("A1", None).unwrap();
        c.begin_incoming(call("B2", CallPhase::Active, CallDirection::In), offer()).unwrap();
        assert!(c.set_peer_camera("B2", false).is_none(), "chamada de voz não tem câmera");
    }

    #[test]
    fn portas_de_audio_nulas_abrem() {
        let (mic, speaker, _guard) = open_ports(&NullAudio).unwrap();
        // O adaptador entrega os mesmos canais para a biblioteca.
        use whatsapp_rust::voip::{AudioSink as _, AudioSource as _};
        assert!(speaker.playout().try_send(vec![0; 960]).is_ok());
        assert!(mic.frames().try_recv().is_err());
    }
}
