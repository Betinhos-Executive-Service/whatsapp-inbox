//! Chamadas de voz no cliente real: cola entre os eventos e a `voip()` da biblioteca, o gerenciador
//! (`crate::calls`) e o áudio do aparelho. O registro no chat continua com `Core::on_call`.

use inbox_core::calls::{Call, CallDirection, CallFailure, CallPhase, EndReason, OwnCamera};
use inbox_core::call_audio::Tone;
use whatsapp_rust::CallError;
use whatsapp_rust::voip::{CallEvent, CallHandle, VIDEO_UPGRADE_TIMEOUT, VideoUpgradeToken};
use whatsapp_rust::wacore::types::call::{CallAction, IncomingCall};

use super::*;
use crate::calls::{EarlyEnd, Ended, Step, device_reject, end_of_reject, end_of_terminate, open_ports, step_of_event};
use crate::camera::Line;
use crate::video::{Act, VideoIn, VideoLink};

/// O prazo da biblioteca para um pedido de vídeo, com folga: ela solta a câmera sem mandar evento.
const REQUEST_LIMIT: Duration = VIDEO_UPGRADE_TIMEOUT.saturating_add(Duration::from_millis(500));
const NOT_SENT: &str = "Não consegui mandar o vídeo para o outro lado.";

/// Quem pede quadro-chave ao outro lado; vazio até a biblioteca devolver a chamada (o pedido se repete).
type OnAir = Arc<OnceLock<Arc<dyn VideoLink>>>;

fn open_video(on_air: &OnAir) -> Result<VideoIn> {
    let peer = on_air.clone();
    VideoIn::open(move || {
        if let Some(call) = peer.get() {
            call.ask_keyframe();
        }
    })
}

fn call_ev(id: &str, from: &str, status: CallStatus) -> CallEv {
    CallEv { id: id.to_owned(), from: from.to_owned(), caller_pn: None, group_jid: None, is_group: false, is_video: false, offline: false, at_secs: None, status }
}

impl Inner {
    fn emit_call(&self, call: &Call) {
        // Voz que virou vídeo: o registro no chat sai como de vídeo.
        if call.video && let Some(k) = self.core.calls().get_mut(&call.id) {
            k.video = true;
        }
        self.calls.tell(call, |now| self.core.emit(WaEvent::Call(Box::new(now.clone()))));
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
            camera: OwnCamera::Off,
            camera_reason: None,
            video_request: None,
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
                    if !me.voice_event(&id, &ev) {
                        return;
                    }
                }
            }
            handle.wait_ended().await;
            me.voice_ended_remotely(&id, None);
        });
    }

    /// Um aviso da biblioteca sobre a chamada `id`; `false` quando ela acabou.
    fn voice_event(self: &Arc<Self>, id: &str, ev: &CallEvent) -> bool {
        self.calls.camera_event(id, ev);
        match step_of_event(ev) {
            Step::Connected => self.voice_connected(id),
            Step::End(reason) => {
                self.voice_ended_remotely(id, reason);
                return false;
            }
            step => self.video_step(id, step),
        }
        true
    }

    /// O que a biblioteca avisou sobre o vídeo da chamada.
    fn video_step(self: &Arc<Self>, id: &str, step: Step) {
        match step {
            Step::PeerCamera(on) => self.show(self.calls.set_peer_camera(id, on)),
            Step::PeerStopped => self.show(self.calls.peer_stopped(id)),
            Step::PeerAsks(request) => {
                // Com a opção desligada o pedido passa como hoje: sem resposta, vence no outro lado.
                if self.store().video_calls() {
                    let (call, round) = self.calls.peer_asks(id, request);
                    self.show(call);
                    self.expire_request(id, round);
                }
            }
            Step::VideoOver => self.show(self.calls.video_over(id)),
            Step::Keyframe => self.calls.force_keyframe(id),
            Step::Connected | Step::End(_) | Step::Ignore => {}
        }
    }

    fn show(&self, changed: Option<Call>) {
        if let Some(call) = changed {
            self.emit_call(&call);
        }
    }

    fn expire_request(self: &Arc<Self>, id: &str, round: u64) {
        let (me, id) = (self.clone(), id.to_owned());
        self.spawn(async move {
            tokio::time::sleep(REQUEST_LIMIT).await;
            me.show(me.calls.request_expired(&id, round));
        });
    }

    /// Liga (ou troca) a câmera da chamada; ela abre em segundo plano e o `Call` conta o resultado. `since` é
    /// `calls.releases()` de quando a pessoa pediu: bloqueio ou opção desligada desde então vencem o pedido.
    fn camera_on(self: &Arc<Self>, id: &str, device: Option<&str>, since: u64) -> Result<Call, CallFailure> {
        if !self.store().video_calls() {
            return Err(CallFailure::Unsupported);
        }
        let device = device.map(String::from).or_else(|| self.store().call_camera());
        // `Weak`: câmera ligada não segura o cliente vivo.
        let (me, call) = (Arc::downgrade(self), id.to_owned());
        let now = self.calls.start_camera(id, device, since, move |number, out| {
            let Some(me) = me.upgrade() else { return };
            if let Err(why) = out {
                me.core.diag(format!("câmera da chamada: {why}"));
            }
            if let Some(changed) = me.calls.camera_reported(&call, number, out) {
                me.emit_call(&changed);
                me.video_settle_soon(&call);
            }
        })?;
        self.emit_call(&now);
        Ok(now)
    }

    fn video_settle_soon(self: &Arc<Self>, id: &str) {
        let (me, id) = (self.clone(), id.to_owned());
        self.spawn(async move { me.video_settle(&id).await });
    }

    /// Deixa a biblioteca (e o outro lado) de acordo com a câmera. Cada mudança chama de novo; uma por vez.
    async fn video_settle(self: &Arc<Self>, id: &str) {
        let Some(lane) = self.calls.lane(id) else { return };
        let _lane = lane.lock().await;
        // Pedido vencido do outro lado: segue com um meu, na segunda volta.
        for _ in 0..2 {
            let Some(talk) = self.calls.talk(id) else { return };
            let sent = match (talk.act, talk.sink) {
                (Act::Nothing, _) => return,
                (Act::Stop, _) => {
                    if let Err(e) = talk.link.stop().await {
                        self.core.diag(format!("câmera desligada, mas não consegui avisar o outro lado: {e}"));
                    }
                    return;
                }
                (_, None) => return self.show(self.calls.camera_refused(id, NOT_SENT)),
                (Act::Start, Some(sink)) => talk.link.start(talk.line, sink).await,
                (Act::Resume, Some(sink)) => talk.link.resume(talk.line, sink).await,
                (Act::Accept(request), Some(sink)) => match talk.link.accept(request, talk.line, sink).await {
                    Err(CallError::VideoUpgradeExpired) => {
                        self.show(self.calls.forget_request(id));
                        continue;
                    }
                    done => done,
                },
            };
            match sent {
                Err(e) => {
                    self.core.diag(format!("o vídeo da chamada não saiu: {e}"));
                    self.show(self.calls.camera_refused(id, NOT_SENT));
                }
                Ok(()) if talk.act == Act::Start => {
                    let (call, round) = self.calls.asked(id);
                    self.show(call);
                    if let Some(round) = round {
                        self.expire_request(id, round);
                    }
                }
                // Religar a minha não diz nada da câmera do outro lado.
                Ok(()) if talk.act == Act::Resume && talk.video => {}
                Ok(()) => self.show(self.calls.became_video(id)),
            }
            return;
        }
    }

    pub(super) fn camera_release(self: &Arc<Self>) {
        if let Some(call) = self.calls.release_camera() {
            self.emit_call(&call);
            self.video_settle_soon(&call.id);
        }
    }

    fn voice_connected(self: &Arc<Self>, id: &str) {
        let now = now_ms();
        if let Some(call) = self.calls.connect(id, now) {
            self.calls.audio().ring(None);
            if let Some(k) = self.core.calls().get_mut(id) {
                k.accepted_at = Some(now);
            }
            self.emit_call(&call);
            // Quem ligou ou atendeu sem câmera avisa agora: antes o outro lado não ouviria.
            self.video_settle_soon(id);
        }
    }

    // ---- ações da tela

    /// Liga ou desliga a câmera numa chamada de vídeo; ligada com outro `device`, troca.
    pub(super) async fn voice_camera(self: &Arc<Self>, id: &str, on: bool, device: Option<&str>) -> Result<Call> {
        let now = self.calls.current().filter(|c| c.id == id).ok_or(CallFailure::NotFound)?;
        if on {
            if now.state == CallPhase::Ringing {
                return Err(CallFailure::NotAnswered.into());
            }
            if !now.video && now.video_request != Some(CallDirection::Out) {
                return Err(CallFailure::NoVideo.into());
            }
            self.camera_on(id, device, self.calls.releases())?;
        } else {
            self.show(self.calls.stop_camera(id));
        }
        self.video_settle(id).await;
        self.now(id)
    }

    fn now(&self, id: &str) -> Result<Call> {
        Ok(self.calls.current().filter(|c| c.id == id).ok_or(CallFailure::NotFound)?)
    }

    /// Voz → vídeo: aceita o pedido do outro lado ou faz o meu.
    pub(super) async fn voice_video(self: &Arc<Self>, id: &str, accept: bool) -> Result<Call> {
        let since = self.calls.releases();
        let now = self.now(id)?;
        let request = self.calls.peer_request(id);
        if accept {
            return self.to_the_end(id, move |me, id| async move { me.video_accept(&id, request?, since).await }).await;
        }
        // Os dois querem: responder é mais curto que pedir.
        if let Ok(request) = request {
            return self.to_the_end(id, move |me, id| async move { me.video_accept(&id, request, since).await }).await;
        }
        self.video_room(id)?;
        if !now.video {
            self.show(self.calls.i_ask(id));
        }
        // O pedido sai quando a câmera abrir (`video_settle`): sem câmera não há o que oferecer.
        self.camera_on(id, None, since)?;
        self.now(id)
    }

    /// Atender segue até o fim mesmo que a página que pediu suma no meio: parado ali, a câmera ficaria ligada numa
    /// chamada que ninguém acompanha.
    async fn to_the_end<F: Future<Output = Result<Call>> + Send + 'static>(self: &Arc<Self>, id: &str, work: impl FnOnce(Arc<Self>, String) -> F) -> Result<Call> {
        tokio::spawn(work(self.clone(), id.to_owned())).await?
    }

    /// O decodificador do que vai chegar, numa chamada que começou só com voz.
    fn video_room(&self, id: &str) -> Result<()> {
        self.calls.ensure_video(id, |link| {
            let on_air = OnAir::default();
            let _ = on_air.set(link);
            open_video(&on_air)
        })
    }

    /// Responde já, sem esperar a câmera abrir: o pedido vale poucos segundos.
    async fn video_accept(self: &Arc<Self>, id: &str, request: VideoUpgradeToken, since: u64) -> Result<Call> {
        self.video_room(id)?;
        let lane = self.calls.lane(id).ok_or(CallFailure::NotFound)?;
        {
            let _lane = lane.lock().await;
            let talk = self.calls.talk(id).ok_or(CallFailure::NotFound)?;
            let sink = talk.sink.ok_or(CallFailure::NotFound)?;
            match talk.link.accept(request, talk.line, sink).await {
                Ok(()) => self.show(self.calls.became_video(id)),
                Err(CallError::VideoUpgradeExpired) => {
                    self.show(self.calls.forget_request(id));
                    return Err(CallFailure::RequestGone.into());
                }
                Err(e) => bail!("Não consegui aceitar o vídeo: {e}"),
            }
        }
        // Já aceito: sem câmera a chamada segue só recebendo, e o outro lado fica sabendo.
        let _ = self.camera_on(id, None, since);
        self.video_settle_soon(id);
        self.now(id)
    }

    pub(super) async fn voice_dial(self: &Arc<Self>, jid: &str, video: bool) -> Result<Call> {
        let since = self.calls.releases();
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
        let on_air = OnAir::default();
        let line = Line::default();
        let video = video
            .then(|| open_video(&on_air).inspect_err(|e| self.core.diag(format!("ligando sem vídeo, o decodificador não abriu: {e:#}"))).ok())
            .flatten();
        let voip = client.voip();
        let dial = voip.call(&peer).audio(mic, speaker);
        let dial = if let Some(v) = &video { dial.video(line.clone(), v.sink()) } else { dial };
        let handle = dial.start().await.map_err(|e| anyhow!("Não consegui ligar: {e}"))?;
        let _ = on_air.set(Arc::new(handle.clone()));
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
            video: video.is_some(),
            peer_camera_off: false,
            camera: OwnCamera::Off,
            camera_reason: None,
            video_request: None,
        };
        self.core.dial_call(&id, jid, call.video);
        // Toque e aviso antes de a chamada ocupar a vaga: um fim que chegue depois sai depois deles.
        self.calls.audio().ring(Some(Tone::Ringback));
        self.emit_call(&call);
        let early = self.calls.finish_dial(dialing, call.clone(), handle.clone(), guard, video, line);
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
        // Só com a chamada no ar: ligação que falhou não acende a câmera.
        if call.video {
            return Ok(self.camera_on(&id, None, since).unwrap_or(call));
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

    pub(super) async fn voice_accept(self: &Arc<Self>, id: &str, camera: bool) -> Result<Call> {
        self.to_the_end(id, move |me, id| async move { me.answer(&id, camera).await }).await
    }

    async fn answer(self: &Arc<Self>, id: &str, camera: bool) -> Result<Call> {
        let since = self.calls.releases();
        let client = self.ready()?;
        let incoming = self.calls.pending_offer(id)?;
        let connecting = self.calls.set_phase(id, CallPhase::Connecting).ok_or(CallFailure::NotFound)?;
        self.calls.audio().ring(None);
        self.emit_call(&connecting);
        let on_air = OnAir::default();
        let video = self.incoming_video(&connecting, || open_video(&on_air));
        let line = self.calls.line(id).unwrap_or_default();
        if camera && video.is_some() {
            let _ = self.camera_on(id, None, since);
        }
        let started: Result<(CallHandle, Box<dyn Send>)> = async {
            let (mic, speaker, guard) = open_ports(&**self.calls.audio())?;
            let voip = client.voip();
            let answer = voip.accept(&incoming).audio(mic, speaker);
            let answer = if let Some(v) = &video { answer.video(line, v.sink()) } else { answer };
            let handle = answer.start().await.map_err(|e| anyhow!("Não consegui atender: {e}"))?;
            Ok((handle, guard))
        }
        .await;
        match started {
            Ok((handle, guard)) => {
                let _ = on_air.set(Arc::new(handle.clone()));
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
    use std::sync::atomic::AtomicUsize;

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
        (WhatsApp::with_audio(store, dir, rings.clone(), None), rings)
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

    // ---- a própria câmera e voz → vídeo

    use inbox_core::call_camera::{CAMERA_FAILED, CAMERA_LOST, CAMERA_NONE, CallCamera, CameraDevice, CameraStream, FakeCamera, SharedCamera};
    use inbox_core::call_video::Frame;
    use whatsapp_rust::voip::{TimedVideoFrame, VideoSource, VideoState};

    use crate::video::Sink;

    /// A biblioteca de mentira: guarda os estados como ela e lê a câmera pelo canal que recebeu.
    struct FakeLink {
        states: Mutex<(VideoState, VideoState)>,
        said: Mutex<Vec<&'static str>>,
        source: Mutex<Option<inbox_core::call_audio::async_channel::Receiver<TimedVideoFrame>>>,
        /// O pedido do outro lado que ainda vale.
        pending: Mutex<Option<VideoUpgradeToken>>,
        refuse: AtomicBool,
        /// Fechada, `start` e `accept` esperam como a rede faria.
        gate: tokio::sync::watch::Sender<bool>,
    }

    impl FakeLink {
        fn new(state: VideoState) -> Arc<Self> {
            Arc::new(Self { states: Mutex::new((state, state)), said: Mutex::default(), source: Mutex::default(), pending: Mutex::default(), refuse: AtomicBool::new(false), gate: tokio::sync::watch::channel(true).0 })
        }
        fn attach(&self, what: &'static str, line: &Line) -> Result<(), CallError> {
            self.said.lock().unwrap().push(what);
            if self.refuse.load(Ordering::SeqCst) {
                return Err(CallError::EmptyCallId);
            }
            *self.source.lock().unwrap() = line.timed_frames();
            Ok(())
        }
        async fn network(&self, what: &'static str) {
            if !*self.gate.borrow() {
                self.said.lock().unwrap().push(what);
            }
            self.gate.subscribe().wait_for(|open| *open).await.unwrap();
        }
        fn said(&self) -> Vec<&'static str> {
            self.said.lock().unwrap().clone()
        }
        fn set(&self, mine: VideoState, peer: VideoState) {
            *self.states.lock().unwrap() = (mine, peer);
        }
        async fn frame(&self) -> Vec<u8> {
            let source = self.source.lock().unwrap().clone().expect("a biblioteca não recebeu a câmera");
            tokio::time::timeout(Duration::from_secs(10), source.recv()).await.expect("sem quadro").unwrap().data
        }
    }

    #[async_trait]
    impl VideoLink for FakeLink {
        fn states(&self) -> Option<(VideoState, VideoState)> {
            Some(*self.states.lock().unwrap())
        }
        fn ask_keyframe(&self) {}
        async fn start(&self, line: Line, _: Sink) -> Result<(), CallError> {
            self.network("start…").await;
            self.attach("start", &line)?;
            self.states.lock().unwrap().0 = VideoState::UpgradeRequestV2;
            Ok(())
        }
        async fn accept(&self, request: VideoUpgradeToken, line: Line, _: Sink) -> Result<(), CallError> {
            if self.pending.lock().unwrap().take() != Some(request) {
                self.said.lock().unwrap().push("vencido");
                return Err(CallError::VideoUpgradeExpired);
            }
            self.network("accept…").await;
            self.attach("accept", &line)?;
            self.set(VideoState::Enabled, VideoState::Enabled);
            Ok(())
        }
        async fn resume(&self, line: Line, _: Sink) -> Result<(), CallError> {
            self.attach("resume", &line)?;
            self.states.lock().unwrap().0 = VideoState::Enabled;
            Ok(())
        }
        async fn stop(&self) -> Result<(), CallError> {
            self.said.lock().unwrap().push("stop");
            self.states.lock().unwrap().0 = VideoState::Stopped;
            Ok(())
        }
    }

    fn is_key(unit: &[u8]) -> bool {
        unit.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 5)
    }

    struct CallRig {
        wa: WhatsApp,
        link: Arc<FakeLink>,
        camera: Arc<SharedCamera>,
        opened: Arc<AtomicUsize>,
        released: Arc<AtomicUsize>,
    }

    fn call_of(video: bool, state: CallPhase) -> Call {
        let jid = "5521999999999@s.whatsapp.net".to_string();
        Call { id: "A1".into(), peer: jid.clone(), chat_jid: jid, name: None, direction: CallDirection::Out, state, muted: false, started_at: None, end_reason: None, video, peer_camera_off: false, camera: OwnCamera::Off, camera_reason: None, video_request: None }
    }

    /// Chamada em curso, de voz ou de vídeo, com câmera de mentira.
    fn in_call(name: &str, video: bool, state: CallPhase) -> CallRig {
        let fake = FakeCamera::new(&[("a", "Primeira"), ("b", "Segunda"), ("ocupada", "Em uso")]);
        let (opened, released) = (fake.opened.clone(), fake.released.clone());
        in_call_with(name, video, state, Arc::new(fake), opened, released)
    }

    fn in_call_with(name: &str, video: bool, state: CallPhase, camera: Arc<dyn CallCamera>, opened: Arc<AtomicUsize>, released: Arc<AtomicUsize>) -> CallRig {
        let dir = std::env::temp_dir().join(format!("inbox-camera-chamada-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(Store::open(dir.join("t.db").to_str().unwrap()).unwrap());
        store.set_setting("prefs", ON).unwrap();
        let camera = SharedCamera::new(camera);
        let wa = WhatsApp::with_audio(store, dir, Arc::new(NullAudio), Some(camera.clone()));
        wa.0.rt.set(Handle::current()).unwrap();
        let link = FakeLink::new(if video { VideoState::Enabled } else { VideoState::Disabled });
        let rig = CallRig { wa, link, camera, opened, released };
        rig.place(video, state);
        rig
    }

    impl CallRig {
        fn place(&self, video: bool, state: CallPhase) {
            let call = call_of(video, state);
            self.wa.0.core.dial_call("A1", &call.chat_jid, video);
            self.wa.0.calls.place(call, self.link.clone(), video.then(|| VideoIn::open(|| {}).unwrap()));
        }
        fn counts(&self) -> (usize, usize) {
            (self.opened.load(Ordering::SeqCst), self.released.load(Ordering::SeqCst))
        }
        async fn until(&self, what: &str, done: impl Fn(&Self) -> bool) {
            tokio::time::timeout(Duration::from_secs(12), async {
                while !done(self) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("{what}: {:?} {:?} {:?}", self.wa.current_call(), self.counts(), self.link.said()));
        }
        async fn camera(&self, camera: OwnCamera) {
            self.until(&format!("câmera {camera:?}"), |r| r.call().camera == camera).await;
        }
        async fn off(&self) {
            self.until("câmera solta", |r| r.counts().0 == r.counts().1 && !r.camera.claimed()).await;
        }
        fn call(&self) -> Call {
            self.wa.current_call().unwrap()
        }
        fn camera_on(&self) -> Call {
            self.wa.0.camera_on("A1", None, self.wa.0.calls.releases()).unwrap()
        }
        fn step(&self, step: Step) {
            self.wa.0.video_step("A1", step);
        }
        fn peer_asks(&self) -> VideoUpgradeToken {
            let request = VideoUpgradeToken::builder().generation(1).epoch(self.link.said().len() as u64 + 1).build();
            *self.link.pending.lock().unwrap() = Some(request);
            self.link.set(self.link.states().unwrap().0, VideoState::UpgradeRequestV2);
            self.step(Step::PeerAsks(request));
            request
        }
    }

    /// Cenários 1 e 2: a chamada de vídeo (feita ou atendida) manda a câmera pela fonte dada à biblioteca.
    #[tokio::test(flavor = "multi_thread")]
    async fn chamada_de_video_manda_a_camera() {
        for (name, state) in [("feita", CallPhase::Calling), ("atendida", CallPhase::Connecting)] {
            let r = in_call(name, true, state);
            // A mesma linha que `voice_dial` e `voice_accept` entregam em `.video(line, sink)`.
            *r.link.source.lock().unwrap() = r.wa.0.calls.line("A1").unwrap().timed_frames();
            let mut events = r.wa.subscribe();
            assert_eq!(r.camera_on().camera, OwnCamera::Starting);
            r.camera(OwnCamera::On).await;
            let first = r.link.frame().await;
            assert!(first.starts_with(&[0, 0, 0, 1]) && is_key(&first));
            let seen: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).filter_map(|e| if let WaEvent::Call(c) = e { Some(c.camera) } else { None }).collect();
            assert_eq!(seen, [OwnCamera::Starting, OwnCamera::On]);
            r.wa.0.voice_connected("A1");
            let mut own = r.wa.own_video().unwrap();
            own.changed().await.unwrap();
            assert!(own.borrow().is_some());
            assert!(r.link.said().is_empty(), "a biblioteca já abriu a chamada com vídeo");
            r.wa.0.voice_end("A1", None).unwrap();
            r.off().await;
        }
    }

    /// Cenários 3, 4 e 5.
    #[tokio::test(flavor = "multi_thread")]
    async fn desligar_religar_trocar_e_pedido_de_quadro_chave() {
        let r = in_call("liga", true, CallPhase::Active);
        r.wa.call_camera("A1", true, None).await.unwrap();
        r.camera(OwnCamera::On).await;
        let mut own = r.wa.own_video().unwrap();

        let off = r.wa.call_camera("A1", false, None).await.unwrap();
        assert_eq!((off.camera, off.video, off.state), (OwnCamera::Off, true, CallPhase::Active));
        assert_eq!(r.link.said(), ["stop"]);
        r.off().await;
        assert!(r.wa.own_video().is_none());
        assert!(own.wait_for(|_| false).await.is_err(), "a conexão da própria imagem fecha");
        // De novo, nada muda.
        r.wa.call_camera("A1", false, None).await.unwrap();
        assert_eq!(r.link.said(), ["stop"]);

        r.wa.call_camera("A1", true, None).await.unwrap();
        r.until("religada", |r| r.link.said() == ["stop", "resume"]).await;
        let first = r.link.frame().await;
        assert!(is_key(&first));

        let mut own = r.wa.own_video().unwrap();
        let now = r.wa.call_camera("A1", true, Some("b")).await.unwrap();
        assert_eq!(now.camera, OwnCamera::Starting);
        r.camera(OwnCamera::On).await;
        assert_eq!((r.counts(), r.link.said().len()), ((3, 2), 2), "trocou sem falar com o outro lado");
        own.changed().await.unwrap();
        while !is_key(&r.link.frame().await) {}
        r.link.frame().await;
        // A mesma de novo não reabre.
        assert_eq!(r.wa.call_camera("A1", true, Some("b")).await.unwrap().camera, OwnCamera::On);
        assert_eq!(r.counts().0, 3);

        // Consome o que já estava na fila; depois só o pedido traz outro quadro-chave.
        r.step(Step::Keyframe);
        let mut waited = 0;
        while !is_key(&r.link.frame().await) {
            waited += 1;
            assert!(waited <= 5, "o pedido não virou quadro-chave");
        }
        r.wa.0.voice_end("A1", None).unwrap();
        r.off().await;
    }

    /// Rede ruim diminui a imagem, por quadro-chave; câmera religada, trocada ou de outra chamada começa de novo.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_camera_acompanha_a_rede_e_a_seguinte_comeca_de_novo() {
        use crate::video_rate::{RateControl, tests::{DROPPED, loss}};
        fn width(r: &CallRig) -> Option<usize> {
            Some(r.wa.own_video()?.borrow().as_ref()?.width)
        }
        async fn starts_over(r: &CallRig) {
            r.camera(OwnCamera::On).await;
            assert_eq!(r.wa.0.calls.camera_setting(), Some(RateControl::default().setting()));
        }
        /// Um corte, que a câmera seguinte não pode herdar.
        fn cut(r: &CallRig) {
            assert!(r.wa.0.voice_event("A1", &loss(100)), "a chamada segue");
            assert!(r.wa.0.calls.camera_setting().unwrap().bitrate < RateControl::default().setting().bitrate);
        }
        let r = in_call("rede", true, CallPhase::Active);
        *r.link.source.lock().unwrap() = r.wa.0.calls.line("A1").unwrap().timed_frames();
        // Sem câmera, o relatório não tem o que mudar.
        assert!(r.wa.0.voice_event("A1", &loss(100)));
        r.wa.call_camera("A1", true, None).await.unwrap();
        starts_over(&r).await;
        r.until("imagem", |r| width(r) == Some(640)).await;

        // Lê sem parar, como a biblioteca, e guarda o tamanho de cada quadro-chave.
        let link = r.link.clone();
        let keys = Arc::new(Mutex::new(Vec::new()));
        let seen = keys.clone();
        let reader = tokio::spawn(async move {
            let mut decoder = inbox_video::VideoDecoder::new().unwrap();
            loop {
                let unit = link.frame().await;
                let frame = decoder.push(&unit, 0, Instant::now()).frame.expect("todo quadro abre: a troca de tamanho veio por quadro-chave");
                if is_key(&unit) {
                    seen.lock().unwrap().push((frame.width, frame.height));
                }
            }
        });
        // Dois cortes, com a folga que separa um do outro: o segundo cruza o degrau.
        cut(&r);
        tokio::time::sleep(Duration::from_millis(850)).await;
        assert!(r.wa.0.voice_event("A1", &DROPPED));
        r.until("menor", |r| width(r) == Some(320)).await;
        r.until("quadro-chave menor", |_| keys.lock().unwrap().last() == Some(&(320, 240))).await;
        assert!(!reader.is_finished());
        reader.abort();

        // Trocar de câmera, desligar e religar, e outra chamada.
        r.wa.call_camera("A1", true, Some("b")).await.unwrap();
        starts_over(&r).await;
        cut(&r);
        r.wa.call_camera("A1", false, None).await.unwrap();
        r.wa.call_camera("A1", true, None).await.unwrap();
        starts_over(&r).await;
        cut(&r);
        assert!(!r.wa.0.voice_event("A1", &CallEvent::Closed(whatsapp_rust::wacore::voip_control::MediaCloseReason::Local)), "acabou");
        r.off().await;
        r.place(true, CallPhase::Active);
        r.camera_on();
        starts_over(&r).await;
        r.wa.0.voice_end("A1", None).unwrap();
        r.off().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn ligar_e_desligar_rapido_termina_como_o_ultimo_pedido() {
        let r = in_call("rapido", true, CallPhase::Active);
        for _ in 0..10 {
            r.wa.call_camera("A1", true, None).await.unwrap();
            r.wa.call_camera("A1", false, None).await.unwrap();
        }
        r.off().await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!((r.call().camera, r.link.states().unwrap().0), (OwnCamera::Off, VideoState::Stopped));
        r.off().await;
    }

    /// Cenário 6, pedir: a câmera abre, o pedido sai, e o aceite (ou a recusa) decide.
    #[tokio::test(flavor = "multi_thread")]
    async fn pedir_video_numa_chamada_de_voz() {
        let r = in_call("pede", false, CallPhase::Active);
        assert_eq!(r.wa.call_camera("A1", true, None).await.unwrap_err().downcast_ref(), Some(&CallFailure::NoVideo));
        for accepted in [false, true] {
            let asked = r.wa.call_video_request("A1", false).await.unwrap();
            assert_eq!((asked.video, asked.video_request, asked.camera), (false, Some(CallDirection::Out), OwnCamera::Starting));
            r.until("pedido", |r| r.link.said().last() == Some(&"start") && r.link.states().unwrap().0.is_upgrade_request()).await;
            assert!(is_key(&r.link.frame().await));
            if accepted {
                r.link.set(VideoState::Enabled, VideoState::Enabled);
                r.step(Step::PeerCamera(true));
                let call = r.call();
                assert_eq!((call.video, call.video_request, call.camera), (true, None, OwnCamera::On));
                assert!(r.wa.call_video().is_some());
            } else {
                // A biblioteca já soltou tudo.
                r.link.set(VideoState::Disabled, VideoState::UpgradeReject);
                r.step(Step::VideoOver);
                assert_eq!(r.call(), call_of(false, CallPhase::Active));
                r.off().await;
            }
        }
        assert_eq!(r.link.said(), ["start", "start"]);
        // Virou vídeo no meio: o registro no chat também.
        r.wa.0.core.calls().get_mut("A1").unwrap().accepted_at = Some(now_ms() - 65_000);
        r.wa.0.voice_end("A1", Some(EndReason::Hangup)).unwrap();
        let texts: Vec<_> = r.wa.0.store().list_messages("5521999999999@s.whatsapp.net", None, 10).unwrap().into_iter().map(|m| m.text).collect();
        assert_eq!(texts, ["Chamada de vídeo · 1 min"]);
        r.off().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pedido_meu_sem_resposta_ou_cancelado_solta_a_camera() {
        let r = in_call("sem-resposta", false, CallPhase::Active);
        r.wa.call_video_request("A1", false).await.unwrap();
        r.until("pedido", |r| r.link.said() == ["start"]).await;
        // O prazo da biblioteca vence sem evento.
        r.until("vencido", |r| r.call().video_request.is_none()).await;
        assert_eq!(r.call(), call_of(false, CallPhase::Active));
        r.off().await;

        r.link.set(VideoState::Disabled, VideoState::Disabled);
        r.wa.call_video_request("A1", false).await.unwrap();
        r.until("pedido", |r| r.link.said() == ["start", "start"]).await;
        r.wa.call_camera("A1", false, None).await.unwrap();
        assert_eq!(r.link.said(), ["start", "start", "stop"]);
        assert_eq!(r.call(), call_of(false, CallPhase::Active));
        r.off().await;
    }

    /// Cenário 6, aceitar ou ignorar o pedido do outro lado.
    #[tokio::test(flavor = "multi_thread")]
    async fn pedido_do_outro_lado() {
        let r = in_call("aceita", false, CallPhase::Active);
        assert_eq!(r.wa.call_video_request("A1", true).await.unwrap_err().downcast_ref(), Some(&CallFailure::RequestGone));
        let start = Instant::now();
        r.peer_asks();
        assert_eq!(r.call(), Call { video_request: Some(CallDirection::In), ..call_of(false, CallPhase::Active) });
        r.until("ignorado some", |r| r.call().video_request.is_none()).await;
        assert!(start.elapsed() >= Duration::from_secs(5));
        assert_eq!((r.counts(), r.link.said().len()), ((0, 0), 0), "ignorar não faz nada");
        assert_eq!(r.wa.call_video_request("A1", true).await.unwrap_err().downcast_ref(), Some(&CallFailure::RequestGone));

        // Retirado antes: some, e aceitar tarde não liga a câmera.
        r.peer_asks();
        *r.link.pending.lock().unwrap() = None;
        assert_eq!(r.wa.call_video_request("A1", true).await.unwrap_err().downcast_ref(), Some(&CallFailure::RequestGone));
        assert_eq!((r.call().video_request, r.counts()), (None, (0, 0)));

        r.peer_asks();
        let call = r.wa.call_video_request("A1", true).await.unwrap();
        assert_eq!((call.video, call.video_request, call.camera), (true, None, OwnCamera::Starting));
        assert!(is_key(&r.link.frame().await));
        assert_eq!(r.link.said(), ["vencido", "accept"]);
        r.wa.0.voice_end("A1", None).unwrap();
        r.off().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pedido_do_outro_lado_com_a_opcao_desligada_nao_aparece() {
        let r = in_call("opcao", false, CallPhase::Active);
        r.wa.0.store().set_setting("prefs", None).unwrap();
        r.peer_asks();
        assert_eq!(r.call(), call_of(false, CallPhase::Active));
    }

    /// Cenário 7: sem câmera a chamada segue recebendo, e o outro lado sabe.
    #[tokio::test(flavor = "multi_thread")]
    async fn sem_camera_a_chamada_segue_so_recebendo() {
        let none = in_call_with("nenhuma", true, CallPhase::Calling, Arc::new(FakeCamera::default()), Arc::default(), Arc::default());
        none.camera_on();
        none.camera(OwnCamera::Unavailable).await;
        assert!(none.link.said().is_empty(), "chamando, o outro lado não ouviria");
        none.wa.0.voice_connected("A1");
        none.until("avisado", |r| r.link.said() == ["stop"]).await;
        let call = none.call();
        assert_eq!((call.state, call.video, call.camera_reason.as_deref()), (CallPhase::Active, true, Some(CAMERA_NONE)));
        assert!(none.wa.call_video().is_some() && none.wa.own_video().is_none());

        let busy = in_call("ocupada", true, CallPhase::Active);
        busy.wa.call_camera("A1", true, Some("ocupada")).await.unwrap();
        busy.camera(OwnCamera::Unavailable).await;
        assert_eq!(busy.call().camera_reason.as_deref(), Some(CAMERA_FAILED));
        // Tentar outra limpa o motivo.
        busy.wa.call_camera("A1", true, Some("a")).await.unwrap();
        busy.camera(OwnCamera::On).await;
        assert_eq!(busy.call().camera_reason, None);

        // Pedir vídeo sem câmera não incomoda o outro lado.
        let ask = in_call_with("pede-sem", false, CallPhase::Active, Arc::new(FakeCamera::default()), Arc::default(), Arc::default());
        ask.wa.call_video_request("A1", false).await.unwrap();
        ask.camera(OwnCamera::Unavailable).await;
        assert_eq!((ask.call().video_request, ask.link.said().len()), (None, 0));
    }

    /// A prévia de Configurações cede quando a chamada quer a câmera, e uma que não cede não trava a chamada.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_chamada_passa_na_frente_de_quem_segura_a_camera() {
        let r = in_call("frente", true, CallPhase::Active);
        let turn = r.camera.turn(Duration::ZERO).await.unwrap();
        let mut claims = r.camera.claims();
        r.wa.call_camera("A1", true, None).await.unwrap();
        assert_eq!(r.call().camera, OwnCamera::Starting);
        claims.wait_for(|n| *n > 0).await.unwrap();
        drop(turn);
        r.camera(OwnCamera::On).await;
        r.wa.call_camera("A1", false, None).await.unwrap();
        r.off().await;

        let _stuck = r.camera.turn(Duration::from_secs(1)).await.unwrap();
        let start = Instant::now();
        r.wa.call_camera("A1", true, None).await.unwrap();
        assert!(start.elapsed() < Duration::from_millis(500), "a ação não espera a vez");
        r.camera(OwnCamera::Unavailable).await;
        assert_eq!(r.call().state, CallPhase::Active);
    }

    /// Câmera que entrega alguns quadros e morre.
    struct Dies(Arc<AtomicUsize>, Arc<AtomicUsize>);
    struct Dying(u32, Arc<AtomicUsize>);
    impl CallCamera for Dies {
        fn devices(&self) -> Vec<CameraDevice> {
            vec![CameraDevice { id: "a".into(), name: "Morre".into() }]
        }
        fn open(&self, _: &str) -> Result<Box<dyn CameraStream>> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Dying(0, self.1.clone())))
        }
    }
    impl CameraStream for Dying {
        fn read(&mut self) -> Result<Option<Frame>> {
            std::thread::sleep(Duration::from_millis(33));
            self.0 += 1;
            anyhow::ensure!(self.0 < 15, "parou");
            Ok(Some(Frame { width: 640, height: 480, rotation: 0, seq: 0, i420: vec![90; 640 * 480 * 3 / 2] }))
        }
    }
    impl Drop for Dying {
        fn drop(&mut self) {
            self.1.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn camera_que_para_no_meio_nao_derruba_a_chamada() {
        let (opened, released) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let r = in_call_with("morre", true, CallPhase::Active, Arc::new(Dies(opened.clone(), released.clone())), opened, released);
        r.wa.call_camera("A1", true, None).await.unwrap();
        r.camera(OwnCamera::On).await;
        r.camera(OwnCamera::Unavailable).await;
        let call = r.call();
        assert_eq!((call.state, call.video, call.camera_reason.as_deref()), (CallPhase::Active, true, Some(CAMERA_LOST)));
        r.until("avisado", |r| r.link.said() == ["stop"]).await;
        r.off().await;
    }

    /// A biblioteca recusou: a câmera não fica ligada sem ninguém ver.
    #[tokio::test(flavor = "multi_thread")]
    async fn video_que_a_biblioteca_recusa_solta_a_camera() {
        let r = in_call("recusa", false, CallPhase::Active);
        r.link.refuse.store(true, Ordering::SeqCst);
        r.wa.call_video_request("A1", false).await.unwrap();
        r.camera(OwnCamera::Unavailable).await;
        assert_eq!((r.call().camera_reason.as_deref(), r.call().video_request), (Some(NOT_SENT), None));
        r.off().await;
    }

    /// Cenário 8: `release_camera` é o que o bloqueio do app chama.
    #[tokio::test(flavor = "multi_thread")]
    async fn soltar_a_camera_deixa_a_chamada_com_audio() {
        let r = in_call("bloqueio", true, CallPhase::Active);
        r.wa.call_camera("A1", true, None).await.unwrap();
        r.camera(OwnCamera::On).await;
        r.wa.release_camera();
        assert_eq!(r.call(), call_of(true, CallPhase::Active));
        r.until("avisado", |r| r.link.said() == ["stop"]).await;
        r.off().await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!((r.call().camera, r.counts()), (OwnCamera::Off, (1, 1)), "não religa sozinha");
    }

    /// Cenário 9: todo fim solta a câmera, inclusive abrindo, e a chamada seguinte começa limpa.
    #[tokio::test(flavor = "multi_thread")]
    async fn todo_fim_solta_a_camera() {
        let r = in_call("fim", true, CallPhase::Active);
        type End = fn(&Arc<Inner>);
        let ends: [(&str, End); 4] = [
            ("o outro desligou", |i| i.voice_ended_remotely("A1", Some(EndReason::RemoteHangup))),
            ("falha", |i| i.voice_ended_remotely("A1", Some(EndReason::Failed))),
            ("queda", |i| i.voice_connection_lost()),
            ("mídia fechou", |i| i.voice_ended_remotely("A1", None)),
        ];
        for (name, end) in ends {
            r.link.set(VideoState::Enabled, VideoState::Enabled);
            r.camera_on();
            r.camera(OwnCamera::On).await;
            end(&r.wa.0);
            assert!(r.wa.current_call().is_none() && r.wa.own_video().is_none(), "{name}");
            r.off().await;
            r.place(true, CallPhase::Active);
            assert_eq!(r.call(), call_of(true, CallPhase::Active), "{name}");
        }
        r.camera_on();
        let ended = r.wa.hangup_call("A1").await.unwrap();
        assert_eq!((ended.state, ended.camera), (CallPhase::Ended, OwnCamera::Off));
        r.off().await;
        r.place(true, CallPhase::Active);
        r.camera_on();
        r.camera(OwnCamera::On).await;
        r.wa.stop().await.unwrap();
        r.off().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_camera_e_a_de_configuracoes() {
        let r = in_call("escolhida", true, CallPhase::Active);
        r.wa.0.store().set_setting("prefs", Some(r#"{"videoCalls":true,"camera":"ocupada"}"#)).unwrap();
        r.wa.call_camera("A1", true, None).await.unwrap();
        r.camera(OwnCamera::Unavailable).await;
        assert_eq!(r.counts(), (0, 0));
    }

    /// Correção 1: pedir de novo não dá vida nova ao pedido.
    #[tokio::test(flavor = "multi_thread")]
    async fn pedir_duas_vezes_ainda_vence() {
        let r = in_call("duas-vezes", false, CallPhase::Active);
        r.wa.call_video_request("A1", false).await.unwrap();
        r.until("pedido", |r| r.link.said() == ["start"]).await;
        let again = r.wa.call_video_request("A1", false).await.unwrap();
        assert_eq!(again.video_request, Some(CallDirection::Out));
        r.until("vencido", |r| r.call().video_request.is_none()).await;
        assert_eq!(r.call(), call_of(false, CallPhase::Active));
        r.off().await;
    }

    /// Correção 2: a câmera desligou (pela pessoa, pelo bloqueio, pela recusa) com o pedido ainda saindo.
    #[tokio::test(flavor = "multi_thread")]
    async fn pedido_desfeito_enquanto_saia_nao_volta() {
        type Undo = fn(&CallRig);
        let undo: [Undo; 3] = [|r| r.wa.0.show(r.wa.0.calls.stop_camera("A1")), |r| r.wa.release_camera(), |r| r.step(Step::VideoOver)];
        for undo in undo {
            let r = in_call("desfeito", false, CallPhase::Active);
            r.link.gate.send_replace(false);
            r.wa.call_video_request("A1", false).await.unwrap();
            r.until("saindo", |r| r.link.said() == ["start…"]).await;
            undo(&r);
            r.link.gate.send_replace(true);
            // A fila da conversa com a biblioteca só anda depois de o `start` acabar.
            r.until("saiu", |r| r.link.said().contains(&"start")).await;
            drop(r.wa.0.calls.lane("A1").unwrap().lock().await);
            assert_eq!(r.call(), call_of(false, CallPhase::Active));
            r.off().await;
        }
    }

    fn last_call(events: &mut tokio::sync::broadcast::Receiver<WaEvent>) -> Option<Call> {
        std::iter::from_fn(|| events.try_recv().ok()).filter_map(|e| if let WaEvent::Call(c) = e { Some(*c) } else { None }).last()
    }

    /// Correção 3: a thread da câmera avisou antes de quem a ligou.
    #[tokio::test(flavor = "multi_thread")]
    async fn aviso_atrasado_nao_apaga_o_resultado() {
        let r = in_call_with("ordem", true, CallPhase::Active, Arc::new(FakeCamera::default()), Arc::default(), Arc::default());
        let mut events = r.wa.subscribe();
        let starting = r.camera_on();
        r.camera(OwnCamera::Unavailable).await;
        r.wa.0.emit_call(&Call { camera: OwnCamera::Starting, camera_reason: None, ..starting.clone() });
        assert_eq!(last_call(&mut events).unwrap().camera, OwnCamera::Unavailable);
        r.wa.0.voice_end("A1", None).unwrap();
        r.wa.0.emit_call(&starting);
        assert_eq!(last_call(&mut events).unwrap().state, CallPhase::Ended);
    }

    /// Correção 4: opção desmarcada, ou bloqueio e desbloqueio, durante a espera de rede.
    #[tokio::test(flavor = "multi_thread")]
    async fn soltar_durante_o_aceite_vence_o_pedido_de_ligar() {
        let r = in_call("espera", false, CallPhase::Active);
        r.link.gate.send_replace(false);
        r.peer_asks();
        let (wa, answer) = (r.wa.0.clone(), async |wa: Arc<Inner>| wa.voice_video("A1", true).await);
        let answered = tokio::join!(answer(wa), async {
            r.until("aceitando", |r| r.link.said() == ["accept…"]).await;
            r.wa.release_camera();
            r.link.gate.send_replace(true);
        });
        let call = answered.0.unwrap();
        assert_eq!((call.video, call.camera), (true, OwnCamera::Off));
        // O outro lado fica sabendo que a câmera não veio.
        r.until("avisado", |r| r.link.said() == ["accept…", "accept", "stop"]).await;
        assert_eq!(r.counts(), (0, 0));

        r.wa.0.store().set_setting("prefs", None).unwrap();
        assert_eq!(r.wa.0.camera_on("A1", None, r.wa.0.calls.releases()), Err(CallFailure::Unsupported));
        assert_eq!(r.counts(), (0, 0));
    }

    /// Correção 5: a página some no meio do aceite; o que ela pediu termina e o fim solta tudo.
    #[tokio::test(flavor = "multi_thread")]
    async fn pagina_que_some_no_aceite_nao_deixa_a_chamada_pela_metade() {
        let r = in_call("some", false, CallPhase::Active);
        r.link.gate.send_replace(false);
        r.peer_asks();
        let wa = r.wa.0.clone();
        let page = tokio::spawn(async move { wa.voice_video("A1", true).await });
        r.until("aceitando", |r| r.link.said() == ["accept…"]).await;
        page.abort();
        assert!(page.await.unwrap_err().is_cancelled());
        r.link.gate.send_replace(true);
        r.camera(OwnCamera::On).await;
        assert!(r.call().video);
        r.wa.0.voice_end("A1", None).unwrap();
        r.off().await;
        assert!(r.wa.0.calls.begin_dial().is_ok(), "a vaga voltou");
    }

    /// Correção 7.
    #[tokio::test(flavor = "multi_thread")]
    async fn outro_lado_que_para_desiste_do_pedido() {
        let r = in_call("para", false, CallPhase::Active);
        r.peer_asks();
        r.step(Step::PeerStopped);
        assert_eq!(r.call(), call_of(false, CallPhase::Active));
        let video = in_call("para-video", true, CallPhase::Active);
        video.step(Step::PeerStopped);
        assert!(video.call().peer_camera_off);
    }

    /// Correção 10.
    #[tokio::test(flavor = "multi_thread")]
    async fn ao_conectar_o_que_a_fila_juntou_sai_e_vem_quadro_chave() {
        let r = in_call("conecta", true, CallPhase::Calling);
        let source = r.wa.0.calls.line("A1").unwrap().timed_frames().unwrap();
        *r.link.source.lock().unwrap() = Some(source.clone());
        r.camera_on();
        r.until("cheia", |_| source.is_full()).await;
        let old = source.recv().await.unwrap().timestamp;
        r.wa.0.voice_connected("A1");
        let first = tokio::time::timeout(Duration::from_secs(5), source.recv()).await.unwrap().unwrap();
        assert!(is_key(&first.data));
        // 4 imagens a 15 por segundo: mais nova que tudo o que estava na fila.
        assert!(first.timestamp - old > 3 * 6000, "{} {old}", first.timestamp);
        r.wa.0.voice_end("A1", None).unwrap();

        // Fila em dia, sem nada perdido: quem pede o quadro-chave é a conexão, não o de tempos em tempos (5 s).
        r.place(true, CallPhase::Calling);
        *r.link.source.lock().unwrap() = r.wa.0.calls.line("A1").unwrap().timed_frames();
        r.camera_on();
        assert!(is_key(&r.link.frame().await));
        r.link.frame().await;
        let start = Instant::now();
        r.wa.0.voice_connected("A1");
        assert!(is_key(&r.link.frame().await));
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    }

    /// Correção 11: o aceite que chega depois de eu desistir não vira vídeo.
    #[tokio::test(flavor = "multi_thread")]
    async fn aceite_atrasado_de_pedido_cancelado_nao_vira_video() {
        let r = in_call("atrasado", false, CallPhase::Active);
        r.wa.call_video_request("A1", false).await.unwrap();
        r.until("pedido", |r| r.link.said() == ["start"]).await;
        r.wa.call_camera("A1", false, None).await.unwrap();
        r.step(Step::PeerCamera(true));
        assert_eq!(r.call(), call_of(false, CallPhase::Active));
        assert!(r.wa.call_video().is_none());
        r.off().await;
    }
}
