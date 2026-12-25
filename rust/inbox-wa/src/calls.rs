//! Chamadas de voz: estado da (única) chamada em curso e o mapeamento do que a biblioteca avisa para
//! o objeto `Call` do contrato (`docs/features/chamadas-voz-video/contrato.md`).
//!
//! Aqui não há rede nem áudio de verdade: só a máquina de estados, sob um `Mutex`, e funções puras
//! de mapeamento. A cola com o cliente do WhatsApp fica em `client.rs`.

use std::sync::{Arc, Mutex, MutexGuard};

use inbox_core::call_audio::{CallAudio, CallAudioPorts};
use inbox_core::call_camera::{CAMERA_FAILED, SharedCamera};
use inbox_core::call_video::Frames;
use inbox_core::calls::{Call, CallDirection, CallFailure, CallPhase, EndReason, OwnCamera};
use whatsapp_rust::voip::{CallEvent, CallHandle, VideoUpgradeToken};
use whatsapp_rust::wacore::types::call::{IncomingCall, VideoState};
use whatsapp_rust::wacore::voip_control::MediaCloseReason;

use crate::camera::{CameraOut, Line};
use crate::video::{Act, Sink, VideoIn, VideoLink, next_act};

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
    /// O outro lado ligou (`true`) ou desligou a câmera. Aceitar o meu pedido de vídeo também é ligar.
    PeerCamera(bool),
    /// O outro lado parou a câmera; o pedido de vídeo dele, se havia, não vale mais.
    PeerStopped,
    /// O outro lado pediu vídeo.
    PeerAsks(VideoUpgradeToken),
    /// Recusa, desistência ou fim do vídeo: a biblioteca já soltou a câmera e a tela, e a chamada volta a ser de voz.
    VideoOver,
    /// A biblioteca precisa de um quadro-chave da câmera.
    Keyframe,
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
        CallEvent::VideoKeyframeNeeded => Step::Keyframe,
        CallEvent::PeerVideoStateChanged { state, upgrade_token, .. } => match state {
            VideoState::UpgradeRequest | VideoState::UpgradeRequestV2 => match upgrade_token {
                Some(request) => Step::PeerAsks(*request),
                // Os dois pediram ao mesmo tempo: a biblioteca já aceitou pelos dois.
                None => Step::PeerCamera(true),
            },
            VideoState::Enabled | VideoState::UpgradeAccept => Step::PeerCamera(true),
            VideoState::Paused => Step::PeerCamera(false),
            VideoState::Stopped => Step::PeerStopped,
            VideoState::Disabled | VideoState::UpgradeReject | VideoState::UpgradeRejectByTimeout | VideoState::UpgradeCancel | VideoState::UpgradeCancelByTimeout | VideoState::Error => Step::VideoOver,
            VideoState::UnknownPeer | VideoState::Unknown(_) => Step::Ignore,
        },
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
/// guarda das portas de áudio, o vídeo que chega e a própria câmera, soltos ao terminar.
struct Slot {
    call: Call,
    incoming: Option<IncomingCall>,
    handle: Option<CallHandle>,
    guard: Option<Box<dyn Send>>,
    video: Option<VideoIn>,
    camera: Option<CameraOut>,
    line: Line,
    link: Option<Arc<dyn VideoLink>>,
    /// Pedido de vídeo do outro lado que a biblioteca ainda guarda. Pode sobrar depois de sair da tela.
    request: Option<VideoUpgradeToken>,
    /// Muda a cada pedido de vídeo, para o prazo de um não encerrar o seguinte.
    round: u64,
    /// Uma conversa sobre vídeo com a biblioteca por vez.
    lane: Arc<tokio::sync::Mutex<()>>,
}

impl Slot {
    fn new(call: Call) -> Self {
        Self { call, incoming: None, handle: None, guard: None, video: None, camera: None, line: Line::default(), link: None, request: None, round: 0, lane: Arc::default() }
    }

    fn camera_off(&mut self) {
        self.camera = None;
        self.call.camera = OwnCamera::Off;
        self.call.camera_reason = None;
    }

    fn camera_failed(&mut self, why: &str) {
        self.camera_off();
        self.call.camera = OwnCamera::Unavailable;
        self.call.camera_reason = Some(why.to_owned());
        self.withdraw();
    }

    /// Retira o meu pedido de vídeo. Sem onde mostrar, um aceite atrasado não transforma a chamada em vídeo.
    fn withdraw(&mut self) {
        if self.call.video_request == Some(CallDirection::Out) {
            self.call.video_request = None;
            if !self.call.video {
                self.video = None;
            }
        }
    }

    fn is_video(&mut self) {
        self.call.video = true;
        self.call.peer_camera_off = false;
        self.call.video_request = None;
        self.request = None;
    }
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
    /// Quantas vezes a câmera foi mandada soltar (bloqueio, opção desligada).
    releases: u64,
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

/// Como falar de vídeo com a biblioteca agora.
pub struct Talk {
    pub act: Act,
    pub link: Arc<dyn VideoLink>,
    pub line: Line,
    pub sink: Option<Sink>,
    /// A chamada já é de vídeo.
    pub video: bool,
}

/// Gerenciador de chamada: uma por vez.
pub struct Calls {
    audio: Arc<dyn CallAudio>,
    camera: Option<Arc<SharedCamera>>,
    state: Mutex<State>,
    /// O último `Call` mandado à tela (`tell`).
    told: Mutex<Option<Call>>,
}

impl Calls {
    pub fn new(audio: Arc<dyn CallAudio>, camera: Option<Arc<SharedCamera>>) -> Self {
        Self { audio, camera, state: Mutex::default(), told: Mutex::default() }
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

    /// Manda `call` à tela por `send`, na ordem em que as coisas aconteceram: a câmera e a biblioteca avisam de outras
    /// threads, então vale o estado de agora, e nada sai depois do fim. O igual ao último não se repete.
    pub fn tell(&self, call: &Call, send: impl FnOnce(&Call)) {
        let mut told = self.told.lock().unwrap_or_else(|e| e.into_inner());
        let now = {
            let st = self.lock();
            match st.slot.as_ref().filter(|s| s.call.id == call.id) {
                Some(s) => s.call.clone(),
                // Discando, a chamada é avisada antes de ocupar a vaga.
                None if (st.dialing && call.state == CallPhase::Calling) || call.state == CallPhase::Ended => call.clone(),
                None => return,
            }
        };
        if told.as_ref() != Some(&now) {
            send(&now);
            *told = Some(now);
        }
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
    pub fn finish_dial(&self, dialing: Dialing<'_>, call: Call, handle: CallHandle, guard: Box<dyn Send>, video: Option<VideoIn>, line: Line) -> Option<EarlyEnd> {
        let mut st = self.lock();
        st.dialing = false;
        let early = st.early.take().filter(|(id, _)| *id == call.id).map(|(_, end)| end);
        st.slot = Some(Slot { link: Some(Arc::new(handle.clone())), handle: Some(handle), guard: Some(guard), video, line, ..Slot::new(call) });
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
        st.slot = Some(Slot { incoming: Some(incoming), ..Slot::new(call) });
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
                s.link = Some(Arc::new(handle.clone()));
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

    /// Muda a chamada `id`; devolve o objeto novo se mudou.
    fn change(&self, id: &str, f: impl FnOnce(&mut Slot)) -> Option<Call> {
        let mut st = self.lock();
        let s = st.slot.as_mut().filter(|s| s.call.id == id)?;
        let before = s.call.clone();
        f(s);
        (s.call != before).then(|| s.call.clone())
    }

    /// A câmera do outro lado; devolve o objeto novo se mudou. Ligada com o meu pedido de vídeo já feito (há onde
    /// mostrar), a chamada vira de vídeo.
    pub fn set_peer_camera(&self, id: &str, on: bool) -> Option<Call> {
        self.change(id, |s| {
            if on && !s.call.video && s.video.is_some() {
                s.is_video();
            } else if s.call.video {
                s.call.peer_camera_off = !on;
            }
        })
    }

    // ---- a própria câmera

    /// Por onde a câmera da chamada `id` chega à biblioteca.
    pub fn line(&self, id: &str) -> Option<Line> {
        self.lock().slot.as_ref().filter(|s| s.call.id == id).map(|s| s.line.clone())
    }

    /// As imagens da própria câmera, enquanto ligada.
    pub fn own_video(&self) -> Option<Frames> {
        let st = self.lock();
        st.slot.as_ref().filter(|s| s.call.camera == OwnCamera::On)?.camera.as_ref().map(CameraOut::frames)
    }

    /// Quantas vezes a câmera foi mandada soltar: leia antes de esperar e entregue a `start_camera`.
    pub fn releases(&self) -> u64 {
        self.lock().releases
    }

    /// Liga a câmera `device`, ou troca a que está ligada por ela; mandada soltar depois de `since`, não liga. `report` vem de outra thread, com o número da
    /// câmera (`CameraOut::start`).
    pub fn start_camera(&self, id: &str, device: Option<String>, since: u64, report: impl Fn(u64, Result<(), &'static str>) + Send + Sync + 'static) -> Result<Call, CallFailure> {
        let mut st = self.lock();
        let released = st.releases != since;
        let s = st.slot.as_mut().filter(|s| s.call.id == id).ok_or(CallFailure::NotFound)?;
        if released || s.camera.as_ref().is_some_and(|c| c.device == device) {
            return Ok(s.call.clone());
        }
        // A de antes sai primeiro (devolve a vez); a tela segue na mesma conexão.
        let mirror = s.camera.take().map(|c| c.mirror());
        match CameraOut::start(self.camera.clone(), device, s.line.clone(), mirror, report) {
            Ok(camera) => {
                s.camera = Some(camera);
                s.call.camera = OwnCamera::Starting;
                s.call.camera_reason = None;
            }
            Err(_) => s.camera_failed(CAMERA_FAILED),
        }
        Ok(s.call.clone())
    }

    /// O que a câmera `number` avisou; de uma que já saiu, nada muda.
    pub fn camera_reported(&self, id: &str, number: u64, out: Result<(), &'static str>) -> Option<Call> {
        self.change(id, |s| {
            if s.camera.as_ref().is_none_or(|c| c.number != number) {
                return;
            }
            match out {
                Ok(()) => s.call.camera = OwnCamera::On,
                Err(why) => s.camera_failed(why),
            }
        })
    }

    /// Desliga a câmera e retira o meu pedido de vídeo, se havia.
    pub fn stop_camera(&self, id: &str) -> Option<Call> {
        self.change(id, |s| {
            s.camera_off();
            s.withdraw();
        })
    }

    /// A biblioteca não aceitou mandar a câmera: ela não fica ligada à toa.
    pub fn camera_refused(&self, id: &str, why: &str) -> Option<Call> {
        self.change(id, |s| s.camera_failed(why))
    }

    /// Desliga a câmera da chamada atual, qualquer que seja.
    pub fn release_camera(&self) -> Option<Call> {
        let id = {
            let mut st = self.lock();
            st.releases += 1;
            st.slot.as_ref()?.call.id.clone()
        };
        self.stop_camera(&id)
    }

    #[cfg(test)]
    pub fn camera_setting(&self) -> Option<crate::video_rate::Setting> {
        self.lock().slot.as_ref()?.camera.as_ref().map(CameraOut::setting)
    }

    /// Entrega à câmera ligada o que a biblioteca avisou sobre a rede. Abrindo, o aviso ainda é da anterior.
    pub fn camera_event(&self, id: &str, ev: &CallEvent) {
        if let Some(camera) = self.lock().slot.as_ref().filter(|s| s.call.id == id && s.call.camera == OwnCamera::On).and_then(|s| s.camera.as_ref()) {
            camera.on_event(ev);
        }
    }

    pub fn force_keyframe(&self, id: &str) {
        if let Some(camera) = self.lock().slot.as_ref().filter(|s| s.call.id == id).and_then(|s| s.camera.as_ref()) {
            camera.force_keyframe();
        }
    }

    // ---- voz → vídeo

    /// Há onde mostrar o vídeo do outro lado; `open` só roda se ainda não havia.
    pub fn ensure_video(&self, id: &str, open: impl FnOnce(Arc<dyn VideoLink>) -> anyhow::Result<VideoIn>) -> anyhow::Result<()> {
        let mut st = self.lock();
        let s = st.slot.as_mut().filter(|s| s.call.id == id).ok_or(CallFailure::NotFound)?;
        let link = s.link.clone().filter(|_| s.call.state == CallPhase::Active).ok_or(CallFailure::NotAnswered)?;
        if s.video.is_none() {
            s.video = Some(open(link)?);
        }
        Ok(())
    }

    /// O outro lado pediu vídeo; devolve a rodada, para o prazo dela.
    pub fn peer_asks(&self, id: &str, request: VideoUpgradeToken) -> (Option<Call>, u64) {
        let mut round = 0;
        let call = self.change(id, |s| {
            s.request = Some(request);
            s.round += 1;
            round = s.round;
            s.call.video_request = Some(CallDirection::In);
        });
        (call, round)
    }

    /// Mostra o meu pedido de vídeo (a biblioteca só o manda com a câmera aberta). Já feito, segue na mesma rodada:
    /// o prazo dele é o único que solta a câmera.
    pub fn i_ask(&self, id: &str) -> Option<Call> {
        self.change(id, |s| {
            if !s.call.video && s.call.video_request != Some(CallDirection::Out) {
                s.round += 1;
                s.call.video_request = Some(CallDirection::Out);
            }
        })
    }

    /// O pedido saiu; devolve a rodada, para o prazo dela. Câmera desligada ou recusa enquanto ele saía: não há mais
    /// pedido a mostrar.
    pub fn asked(&self, id: &str) -> (Option<Call>, Option<u64>) {
        let mut round = None;
        let call = self.change(id, |s| {
            if s.call.video || s.call.camera != OwnCamera::On {
                return;
            }
            if s.call.video_request != Some(CallDirection::Out) {
                s.round += 1;
                s.call.video_request = Some(CallDirection::Out);
            }
            round = Some(s.round);
        });
        (call, round)
    }

    /// O prazo do pedido da rodada `round` acabou sem resposta. Do meu, a biblioteca já soltou tudo e avisou o
    /// outro lado, sem evento: a câmera desliga aqui.
    pub fn request_expired(&self, id: &str, round: u64) -> Option<Call> {
        self.change(id, |s| {
            if s.round != round {
                return;
            }
            if s.call.video_request.take() == Some(CallDirection::Out) {
                s.camera_off();
                s.video = None;
            }
        })
    }

    /// O pedido do outro lado que a tela ainda mostra.
    pub fn peer_request(&self, id: &str) -> Result<VideoUpgradeToken, CallFailure> {
        let st = self.lock();
        let s = st.slot.as_ref().filter(|s| s.call.id == id).ok_or(CallFailure::NotFound)?;
        s.request.filter(|_| s.call.video_request == Some(CallDirection::In)).ok_or(CallFailure::RequestGone)
    }

    /// O pedido do outro lado não vale mais.
    pub fn forget_request(&self, id: &str) -> Option<Call> {
        self.change(id, |s| {
            s.request = None;
            if s.call.video_request == Some(CallDirection::In) {
                s.call.video_request = None;
            }
        })
    }

    /// O outro lado parou a câmera e desistiu do pedido.
    pub fn peer_stopped(&self, id: &str) -> Option<Call> {
        self.change(id, |s| {
            s.request = None;
            if s.call.video_request == Some(CallDirection::In) {
                s.call.video_request = None;
            }
            if s.call.video {
                s.call.peer_camera_off = true;
            }
        })
    }

    /// A chamada passou a ser de vídeo.
    pub fn became_video(&self, id: &str) -> Option<Call> {
        self.change(id, Slot::is_video)
    }

    /// O vídeo acabou para os dois: a biblioteca já soltou câmera e tela.
    pub fn video_over(&self, id: &str) -> Option<Call> {
        self.change(id, |s| {
            s.camera_off();
            s.video = None;
            s.request = None;
            s.call.video = false;
            s.call.peer_camera_off = false;
            s.call.video_request = None;
        })
    }

    pub fn lane(&self, id: &str) -> Option<Arc<tokio::sync::Mutex<()>>> {
        self.lock().slot.as_ref().filter(|s| s.call.id == id).map(|s| s.lane.clone())
    }

    /// O que pedir à biblioteca agora. `None` antes de a chamada estar ativa: o outro lado não ouviria.
    pub fn talk(&self, id: &str) -> Option<Talk> {
        let st = self.lock();
        let s = st.slot.as_ref().filter(|s| s.call.id == id && s.call.state == CallPhase::Active)?;
        let link = s.link.clone()?;
        let act = next_act(s.call.camera, s.call.video, link.states()?, s.request);
        Some(Talk { act, link, line: s.line.clone(), sink: s.video.as_ref().map(VideoIn::sink), video: s.call.video })
    }

    /// Uma chamada em curso sem a biblioteca por trás.
    #[cfg(test)]
    pub fn place(&self, call: Call, link: Arc<dyn VideoLink>, video: Option<VideoIn>) {
        self.lock().slot = Some(Slot { link: Some(link), video, ..Slot::new(call) });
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
        // O que a câmera juntou enquanto chamava é velho, e a referência se perdeu.
        s.line.restart();
        if let Some(camera) = &s.camera {
            camera.force_keyframe();
        }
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
        let Slot { mut call, incoming, handle, guard, video, camera, .. } = st.slot.take()?;
        drop(st);
        call.camera = OwnCamera::Off;
        call.camera_reason = None;
        call.video_request = None;
        let was_active = call.state == CallPhase::Active;
        call.end_reason = Some(reason.unwrap_or_else(|| default_end(call.state)));
        call.state = CallPhase::Ended;
        drop((guard, video, camera));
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
            camera: OwnCamera::Off,
            camera_reason: None,
            video_request: None,
        }
    }

    fn calls() -> Calls {
        Calls::new(Arc::new(NullAudio), None)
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
        assert_eq!(step_of_event(&CallEvent::VideoKeyframeNeeded), Step::Keyframe);
    }

    #[test]
    fn camera_do_outro_lado() {
        let request = VideoUpgradeToken::builder().generation(1).epoch(1).build();
        let estado = |state, upgrade_token| CallEvent::PeerVideoStateChanged {
            source: "5521999999999@s.whatsapp.net".parse().unwrap(),
            call_creator: "5521999999999@s.whatsapp.net".parse().unwrap(),
            state,
            orientation: None,
            upgrade_token,
        };
        for (state, token, step) in [
            (VideoState::Enabled, None, Step::PeerCamera(true)),
            (VideoState::UpgradeAccept, None, Step::PeerCamera(true)),
            (VideoState::Paused, None, Step::PeerCamera(false)),
            (VideoState::Stopped, None, Step::PeerStopped),
            (VideoState::UpgradeRequestV2, Some(request), Step::PeerAsks(request)),
            (VideoState::UpgradeRequestV2, None, Step::PeerCamera(true)),
            (VideoState::Disabled, None, Step::VideoOver),
            (VideoState::UpgradeReject, None, Step::VideoOver),
            (VideoState::UpgradeCancelByTimeout, None, Step::VideoOver),
            (VideoState::Unknown(42), None, Step::Ignore),
        ] {
            assert_eq!(step_of_event(&estado(state, token)), step, "{state:?}");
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
