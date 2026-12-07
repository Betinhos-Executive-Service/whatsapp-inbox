//! Eventos do cliente do WhatsApp para a tela (SSE), logs e tarefas periódicas, porte do que
//! `startApp` faz em `server/app.ts` (`client.on(...)`, `fireReminders`, `incomingRouter`).

use std::collections::HashMap;
use std::time::Duration;

use inbox_core::js::now_ms;
use inbox_core::types::Chat;
use inbox_core::wa::{ConnectionState, MessageEvent, WaEvent};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;

use crate::app::Shared;
use crate::dlog;

/// Áudios que chegaram na fila offline: só baixam quando a fila termina, um por vez.
#[derive(Default)]
struct Incoming {
    deferred: HashMap<String, Vec<(Chat, String)>>,
}

impl Incoming {
    fn message(&mut self, app: &Shared, event: &MessageEvent) {
        let m = &event.message;
        if !event.live || m.from_me {
            return;
        }
        let audio = m.media.as_ref().and_then(|x| x.get("type")).and_then(Value::as_str) == Some("audio");
        if !audio {
            return;
        }
        if event.offline {
            self.deferred.entry(event.chat.jid.clone()).or_default().push((event.chat.clone(), m.id.clone()));
            if !app.wa_state().syncing.unwrap_or(false) {
                self.flush(app);
            }
            return;
        }
        let (app, jid, id) = (app.clone(), event.chat.jid.clone(), m.id.clone());
        tokio::spawn(async move {
            let _ = crate::actions::read_media(&app, &jid, &id, false).await;
        });
    }

    /// Fim da fila: baixa os áudios guardados, um por vez, sem travar o consumo dos eventos.
    fn flush(&mut self, app: &Shared) {
        let jobs: Vec<_> = self.deferred.drain().flat_map(|(_, v)| v).collect();
        if jobs.is_empty() {
            return;
        }
        let app = app.clone();
        tokio::spawn(async move {
            for (chat, id) in jobs {
                let _ = crate::actions::read_media(&app, &chat.jid, &id, false).await;
            }
        });
    }
}

fn on_event(app: &Shared, incoming: &mut Incoming, event: WaEvent) {
    app.ai.on_event(app, &event);
    match event {
        WaEvent::Connection(s) => {
            app.broadcast("connection", &s);
            connection(app, incoming, &s);
        }
        WaEvent::Chat(c) | WaEvent::Read(c) => app.broadcast("chat", &*c),
        WaEvent::Update(u) => app.broadcast("update", &*u),
        WaEvent::Remove(r) => app.broadcast("remove", &*r),
        WaEvent::Presence(p) => app.broadcast("presence", &p),
        WaEvent::Reload => app.broadcast("reload", &Value::Null),
        WaEvent::Delivery(d) => app.delivery.record(&d, now_ms()),
        WaEvent::Diag(line) => dlog::append_rotated(&app.conn_log, &format!("{}  {line}", dlog::stamp(now_ms()))),
        WaEvent::Message(e) => {
            // Reenvio que trocou o aviso: a tela já recebeu o "update".
            if !e.filled {
                app.broadcast("message", &json!({ "message": e.message, "chat": e.chat }));
            }
            incoming.message(app, &e);
        }
    }
}

fn connection(app: &Shared, incoming: &mut Incoming, s: &ConnectionState) {
    if !s.syncing.unwrap_or(false) {
        incoming.flush(app);
    }
}

/// Lembretes vencidos e conversas adiadas que voltaram (a cada 30 s e logo ao abrir).
pub async fn fire_reminders(app: &Shared) {
    let store = app.store.clone();
    let Ok(Ok(fired)) = tokio::task::spawn_blocking(move || store.fire_due_reminders(None)).await else { return };
    for f in fired {
        app.broadcast("chat", &f.chat);
        app.broadcast("reminder", &json!({ "chat": f.chat, "reminder": f.reminder }));
    }
    let now = now_ms();
    let store = app.store.clone();
    let Ok(Ok(woken)) = tokio::task::spawn_blocking(move || store.wake_snoozed(Some(now))).await else { return };
    for chat in woken {
        let reminder = json!({ "id": 0, "chatJid": chat.jid, "dueAt": now, "text": "Conversa adiada voltou para Abertas.", "firedAt": now });
        app.broadcast("chat", &chat);
        app.broadcast("reminder", &json!({ "chat": chat, "reminder": reminder }));
    }
}

/// Liga o consumo dos eventos do WhatsApp, o timer de lembretes e a batida de 25 s do SSE.
pub fn start(app: &Shared) -> Vec<JoinHandle<()>> {
    let mut rx = app.wa.subscribe();
    let a = app.clone();
    let consumer = tokio::spawn(async move {
        let mut incoming = Incoming::default();
        loop {
            match rx.recv().await {
                Ok(event) => on_event(&a, &mut incoming, event),
                // Perdeu eventos: a tela recarrega tudo.
                Err(RecvError::Lagged(_)) => a.broadcast("reload", &Value::Null),
                Err(RecvError::Closed) => break,
            }
        }
    });
    let a = app.clone();
    let reminders = tokio::spawn(async move {
        let mut t = tokio::time::interval(Duration::from_secs(30));
        loop {
            t.tick().await;
            fire_reminders(&a).await;
        }
    });
    let a = app.clone();
    let beat = tokio::spawn(async move {
        let mut t = tokio::time::interval(Duration::from_secs(25));
        t.tick().await;
        loop {
            t.tick().await;
            a.broadcast("ping", &now_ms());
        }
    });
    vec![consumer, reminders, beat]
}
