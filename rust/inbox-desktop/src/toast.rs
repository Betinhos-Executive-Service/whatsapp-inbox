//! Notificação nativa. Linux: D-Bus (notify-rust, com ação de clique). Windows: toast do WinRT
//! (tauri-winrt-notification), que entrega o clique ao app — o plugin de notificação do Tauri não entrega.

use std::path::PathBuf;

pub struct Toast {
    pub title: String,
    pub body: String,
    pub icon: Option<PathBuf>,
    pub silent: bool,
    pub urgent: bool,
    /// Botão "Marcar como lida" além do clique no corpo.
    pub mark_read: bool,
    /// Linux: id do toast anterior da mesma conversa, que este substitui.
    pub replace: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open,
    MarkRead,
}

pub const APP_ID: &str = "br.com.betinhos.whatsapp-inbox";

/// Mostra o toast e chama `on_action` quando a pessoa clica. Devolve o id (Linux) para substituir depois.
#[cfg(unix)]
pub fn show(t: Toast, on_action: impl Fn(Action) + Send + 'static) -> Option<u32> {
    use notify_rust::{Hint, Notification, Urgency};
    let mut n = Notification::new();
    n.appname("WhatsApp Inbox").summary(&t.title).body(&t.body).action("default", "Abrir");
    if t.mark_read {
        n.action("read", "Marcar como lida");
    }
    if let Some(icon) = &t.icon {
        n.icon(&icon.to_string_lossy());
    }
    if t.silent {
        n.hint(Hint::SuppressSound(true));
    }
    if t.urgent {
        n.urgency(Urgency::Critical);
    }
    if let Some(id) = t.replace {
        n.id(id);
    }
    match n.show() {
        Ok(handle) => {
            let id = handle.id();
            // Uma thread curta por toast espera o clique; termina quando o toast fecha.
            std::thread::spawn(move || {
                handle.wait_for_action(|a| match a {
                    "default" => on_action(Action::Open),
                    "read" => on_action(Action::MarkRead),
                    _ => {}
                })
            });
            Some(id)
        }
        Err(e) => {
            eprintln!("Falha ao mostrar a notificação: {e}");
            None
        }
    }
}

#[cfg(windows)]
pub fn show(t: Toast, on_action: impl Fn(Action) + Send + 'static) -> Option<u32> {
    use tauri_winrt_notification::{IconCrop, Sound, Toast as Win};
    let mut w = Win::new(APP_ID).title(&t.title).text1(&t.body).sound(if t.silent { None } else { Some(Sound::Default) });
    if let Some(icon) = &t.icon {
        w = w.icon(icon, IconCrop::Circular, "");
    }
    if t.mark_read {
        w = w.add_button("Marcar como lida", "read");
    }
    let w = w.on_activated(move |action| {
        on_action(if action.as_deref() == Some("read") { Action::MarkRead } else { Action::Open });
        Ok(())
    });
    if let Err(e) = w.show() {
        eprintln!("Falha ao mostrar a notificação: {e}");
    }
    None
}
