//! Eventos do cliente do WhatsApp para a tela (SSE), logs e tarefas periódicas, porte do que
//! `startApp` faz em `server/app.ts` (`client.on(...)`, `fireReminders`, `incomingRouter`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use inbox_core::js::now_ms;
use inbox_core::inputs::ChatHead;
use inbox_core::types::{Chat, Message};
use inbox_core::wa::{ConnectionState, MessageEvent, WaEvent};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;

use crate::app::Shared;
use crate::dlog;

/// IA da fila offline só na conversa que estava Aberta antes de a fila chegar (decisão de 01/12/2026): Aguardando,
/// Resolvida ou arquivada fica sem classificar nem transcrever até alguém abrir. A mensagem nova reabre a conversa,
/// por isso vale o estado de antes (`before`); conversa que não existia nasce Aberta.
pub fn offline_ai_allowed(before: Option<&ChatHead>) -> bool {
    before.is_none_or(|b| b.status == "aberta" && !b.archived)
}

/// O que chegou da fila offline numa conversa.
struct Deferred {
    chat: Chat,
    ai: bool,
    classify: bool,
    audios: Vec<Message>,
    texts: Vec<Message>,
}

/// Mensagens recebidas (`incomingRouter` do Node). Ao vivo: classifica e baixa/transcreve o áudio na hora.
/// Fila offline: guarda por conversa e, só depois do fim dela, classifica as abertas e baixa os áudios um por vez.
/// A notificação do sistema fica com o app desktop, que escuta o evento "message".
#[derive(Default)]
struct Incoming {
    deferred: HashMap<String, Deferred>,
    /// Áudios da fila saem um por vez, também entre sincronizações seguidas.
    audios: Arc<tokio::sync::Mutex<()>>,
    /// Chegou mensagem da fila já sem sincronizar: solta quando acabar o lote que está no canal.
    flush_due: bool,
    /// Traduções automáticas, uma por vez e na ordem de chegada (ao vivo e da fila), sem atrasar os áudios.
    texts: Option<tokio::sync::mpsc::UnboundedSender<(Chat, Message)>>,
}

/// Baixa o áudio e, com `ai`, transcreve se a conversa pedir.
async fn audio(app: &Shared, chat: &Chat, message: &Message, ai: bool) {
    let download = async { let _ = crate::actions::read_media(app, &chat.jid, &message.id, false).await; };
    let transcribe = async {
        if ai && app.ai.should_auto_transcribe(chat) {
            app.ai.auto_transcribe(chat, message).await;
        }
    };
    tokio::join!(download, transcribe);
}

impl Incoming {
    /// Põe a recebida na fila de tradução (um único consumidor, criado na primeira vez).
    fn translate(&mut self, app: &Shared, chat: &Chat, message: &Message) {
        let tx = self.texts.get_or_insert_with(|| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(Chat, Message)>();
            let app = app.clone();
            tokio::spawn(async move {
                while let Some((chat, message)) = rx.recv().await {
                    app.ai.auto_translate(&chat, &message, true).await;
                }
            });
            tx
        });
        let _ = tx.send((chat.clone(), message.clone()));
    }

    fn message(&mut self, app: &Shared, event: &MessageEvent) {
        let (m, chat) = (&event.message, &event.chat);
        if !event.live || m.from_me {
            return;
        }
        // Ligação e avisos não mudam o assunto da conversa: não pedem classificação.
        let asks = m.kind != "call" && m.kind != "system";
        let is_audio = m.media.as_ref().and_then(|x| x.get("type")).and_then(Value::as_str) == Some("audio");
        let plain = m.kind == "text" && m.media.is_none() && !m.text.trim().is_empty();
        if event.offline {
            // A 1ª mensagem da conversa na fila diz como ela estava antes; as seguintes já a veem reaberta.
            let d = self.deferred.entry(chat.jid.clone()).or_insert_with(|| Deferred { chat: chat.clone(), ai: offline_ai_allowed(event.before.as_ref()), classify: false, audios: Vec::new(), texts: Vec::new() });
            d.chat = chat.clone();
            d.classify |= asks;
            if is_audio {
                d.audios.push(m.clone());
            }
            if plain {
                d.texts.push(m.clone());
            }
            if !app.wa_state().syncing.unwrap_or(false) {
                self.flush_due = true;
            }
            return;
        }
        if asks {
            app.ai.schedule_classify(&chat.jid);
        }
        if is_audio {
            let (app, chat, m) = (app.clone(), chat.clone(), m.clone());
            tokio::spawn(async move { audio(&app, &chat, &m, true).await });
        }
        // Uma tradução por vez (mesma fila da offline); não bloqueia o recebimento nem a classificação.
        if plain {
            self.translate(app, chat, m);
        }
    }

    /// Fim da fila: solta o que esperava (classificações já, áudios um por vez sem travar o consumo dos eventos).
    fn flush(&mut self, app: &Shared) {
        self.flush_due = false;
        if self.deferred.is_empty() || app.wa_state().syncing.unwrap_or(false) {
            return;
        }
        let jobs: Vec<Deferred> = self.deferred.drain().map(|(_, d)| d).collect();
        for d in jobs.iter().filter(|d| d.ai && d.classify) {
            app.ai.schedule_classify(&d.chat.jid);
        }
        // Tradução só nas conversas que a IA da fila pode tocar, uma por vez e sem atrasar os áudios.
        for d in jobs.iter().filter(|d| d.ai) {
            for m in &d.texts {
                self.translate(app, &d.chat, m);
            }
        }
        let (app, turn) = (app.clone(), self.audios.clone());
        tokio::spawn(async move {
            let _one_at_a_time = turn.lock().await;
            for d in jobs {
                for m in &d.audios {
                    audio(&app, &d.chat, m, d.ai).await;
                }
            }
        });
    }
}

fn on_event(app: &Shared, incoming: &mut Incoming, event: WaEvent) {
    match event {
        WaEvent::Connection(s) => {
            app.broadcast("connection", &s);
            connection(app, incoming, &s);
        }
        WaEvent::Chat(c) | WaEvent::Read(c) => app.broadcast("chat", &*c),
        WaEvent::Update(u) => app.broadcast("update", &*u),
        WaEvent::Remove(r) => app.broadcast("remove", &*r),
        WaEvent::Presence(p) => app.broadcast("presence", &p),
        WaEvent::Call(c) => {
            if let Some(view) = app.call_view(&c, !app.folder_open()) {
                app.broadcast("call", &view);
            }
        }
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
                Ok(event) => {
                    on_event(&a, &mut incoming, event);
                    // Mensagem atrasada da fila: junta as do mesmo lote e solta quando o canal esvazia.
                    if incoming.flush_due && rx.is_empty() {
                        incoming.flush(&a);
                    }
                }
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
    let lock = tokio::spawn(crate::lock::watch(app.clone()));
    vec![consumer, reminders, beat, lock]
}
