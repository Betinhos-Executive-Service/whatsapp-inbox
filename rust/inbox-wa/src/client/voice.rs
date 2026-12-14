//! Chamadas de voz no cliente real: cola entre os eventos e a `voip()` da biblioteca, o gerenciador
//! (`crate::calls`) e o áudio do aparelho. O registro no chat continua com `Core::on_call`.

use inbox_core::calls::{Call, CallDirection, CallFailure, CallPhase, EndReason};
use inbox_core::call_audio::Tone;
use whatsapp_rust::voip::CallHandle;
use whatsapp_rust::wacore::types::call::{CallAction, IncomingCall};

use super::*;
use crate::calls::{Ended, Step, end_of_reject, end_of_terminate, open_ports, step_of_event};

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
    /// Chamada feita: o registro no chat sai aqui, em qualquer fim (o `on_call` ignora se o sinal do outro lado já gravou).
    fn voice_end(&self, id: &str, reason: Option<EndReason>) -> Option<Ended> {
        let ended = self.calls.end(id, reason)?;
        self.calls.audio().ring(None);
        self.emit_call(&ended.call);
        if ended.call.direction == CallDirection::Out {
            let status = if ended.call.end_reason == Some(EndReason::Rejected) { CallStatus::Reject } else { CallStatus::Terminate };
            self.record_call(&call_ev(id, &ended.call.peer, status));
        }
        Some(ended)
    }

    /// Fim que veio de fora (sinal do outro lado, falha de mídia): se foi falha, avisa o outro lado também.
    fn voice_ended_remotely(self: &Arc<Self>, id: &str, reason: Option<EndReason>) {
        let Some(ended) = self.voice_end(id, reason) else { return };
        if ended.call.end_reason == Some(EndReason::Failed) {
            if ended.was_active && ended.call.direction == CallDirection::In {
                self.record_call(&call_ev(id, &ended.call.peer, CallStatus::Terminate));
            }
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

    /// Oferta, atendimento, recusa e fim de uma chamada (depois de `Core::on_call` registrar no chat).
    pub(super) fn voice_signal(self: &Arc<Self>, c: &IncomingCall) {
        match &c.action {
            CallAction::Offer { call_id, call_creator, caller_pn, is_video, group_jid, .. } => {
                // Vídeo e grupo ficam fora do 1º corte: seguem só no registro do chat e tocando no celular.
                if c.offline || *is_video || group_jid.is_some() {
                    return;
                }
                self.voice_offer(c, call_id, &s(call_creator), caller_pn.as_ref().map(s));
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
            CallAction::Reject { call_id, reason, .. } => {
                if let Some(call) = self.calls.current().filter(|k| &k.id == call_id) {
                    self.voice_ended_remotely(call_id, Some(end_of_reject(reason.as_deref(), &call)));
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

    fn voice_offer(self: &Arc<Self>, c: &IncomingCall, id: &str, creator: &str, caller_pn: Option<String>) {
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
        self.calls.begin_dial()?;
        let started: Result<(CallHandle, Box<dyn Send>)> = async {
            let (mic, speaker, guard) = open_ports(&**self.calls.audio())?;
            let handle = client.voip().call(&peer).audio(mic, speaker).start().await.map_err(|e| anyhow!("Não consegui ligar: {e}"))?;
            Ok((handle, guard))
        }
        .await;
        let (handle, guard) = match started {
            Ok(x) => x,
            Err(e) => {
                self.calls.cancel_dial();
                return Err(e);
            }
        };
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
        };
        self.core.dial_call(&id, jid);
        let call = self.calls.finish_dial(call, handle.clone(), guard);
        // Um Reject que chegou no meio já encerrou a chamada: não toca o chamando de uma chamada que não existe.
        if self.calls.phase_of(&id) == Some(CallPhase::Calling) {
            self.calls.audio().ring(Some(Tone::Ringback));
        }
        self.emit_call(&call);
        self.voice_watch(id, handle);
        Ok(call)
    }

    pub(super) async fn voice_accept(self: &Arc<Self>, id: &str) -> Result<Call> {
        let client = self.ready()?;
        let incoming = self.calls.pending_offer(id)?;
        let connecting = self.calls.set_phase(id, CallPhase::Connecting).ok_or(CallFailure::NotFound)?;
        self.calls.audio().ring(None);
        self.emit_call(&connecting);
        let started: Result<(CallHandle, Box<dyn Send>)> = async {
            let (mic, speaker, guard) = open_ports(&**self.calls.audio())?;
            let handle = client.voip().accept(&incoming).audio(mic, speaker).start().await.map_err(|e| anyhow!("Não consegui atender: {e}"))?;
            Ok((handle, guard))
        }
        .await;
        match started {
            Ok((handle, guard)) => {
                if !self.calls.attach(id, handle.clone(), guard) {
                    // Encerrada durante `Connecting`: o `start()` terminou tarde; derruba o que subiu e devolve o estado final.
                    let _ = handle.terminate().await;
                    return Ok(Call { state: CallPhase::Ended, end_reason: Some(EndReason::Hangup), ..connecting });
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
        let ended = self.voice_end(id, Some(EndReason::Rejected)).ok_or(CallFailure::NotFound)?;
        if let Err(e) = client.voip().reject(&incoming).await {
            self.core.diag(format!("não consegui recusar a chamada: {e}"));
        }
        // Cenário 3: entra a "chamada perdida" que já existe no chat.
        self.core.on_call(&call_ev(id, &ended.call.peer, CallStatus::Timeout))?;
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
        if ended.was_active && ended.call.direction == CallDirection::In {
            // Cenário 7: grava "chamada de voz · mm:ss" no chat.
            self.core.on_call(&call_ev(id, &ended.call.peer, CallStatus::Terminate))?;
        }
        Ok(ended.call)
    }

    pub(super) async fn voice_mute(self: &Arc<Self>, id: &str, muted: bool) -> Result<Call> {
        self.ready()?;
        let handle = self.calls.handle(id).ok_or(CallFailure::NotFound)?;
        handle.set_muted(muted).await.map_err(|e| anyhow!("Não consegui mudar o microfone: {e}"))?;
        let call = self.calls.set_muted(id, muted).ok_or(CallFailure::NotFound)?;
        self.emit_call(&call);
        Ok(call)
    }
}
