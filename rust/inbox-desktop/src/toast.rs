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
    /// Chamada recebida: botões "Atender" e "Recusar" no lugar de "Marcar como lida", sem som do
    /// sistema (o app já toca o toque) e sem sumir sozinho onde a plataforma permite.
    pub call: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open,
    MarkRead,
    Accept,
    Reject,
}

/// Id do botão (o mesmo nos dois sistemas) → ação. Clique no corpo ou id desconhecido: só abre.
pub fn action_from_id(id: Option<&str>) -> Action {
    match id {
        Some("read") => Action::MarkRead,
        Some("accept") => Action::Accept,
        Some("reject") => Action::Reject,
        _ => Action::Open,
    }
}

/// Linux: fecha o toast pelo id. A API do notify-rust só fecha pelo handle, que a thread de espera
/// do clique consome; então o mesmo id é reenviado com tempo mínimo, que o servidor de notificações
/// dispensa (melhor esforço, não verificado em todos os ambientes de desktop).
#[cfg(unix)]
pub fn close(id: u32) {
    if id == 0 {
        return;
    }
    use notify_rust::{Notification, Timeout};
    let _ = Notification::new().appname("WhatsApp Inbox").summary(" ").id(id).timeout(Timeout::Milliseconds(1)).show();
}

/// Windows: a tauri-winrt-notification não devolve o toast mostrado, então não há como retirá-lo
/// (ele some quando a pessoa age ou pela Central de Ações).
#[cfg(windows)]
pub fn close(_id: u32) {}

pub const APP_ID: &str = "br.com.betinhos.whatsapp-inbox";

/// Mostra o toast e chama `on_action` quando a pessoa clica. Devolve o id (Linux) para substituir depois.
#[cfg(unix)]
pub fn show(t: Toast, on_action: impl Fn(Action) + Send + 'static) -> Option<u32> {
    use notify_rust::{Hint, Notification, Urgency};
    let mut n = Notification::new();
    n.appname("WhatsApp Inbox").summary(&t.title).body(&t.body).action("default", "Abrir");
    if t.call {
        n.action("accept", "Atender").action("reject", "Recusar").timeout(notify_rust::Timeout::Never);
    }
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
                    "read" | "accept" | "reject" => on_action(action_from_id(Some(a))),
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
    use tauri_winrt_notification::{IconCrop, Scenario, Sound, Toast as Win};
    let mut w = Win::new(APP_ID).title(&t.title).text1(&t.body).sound(if t.silent || t.call { None } else { Some(Sound::Default) });
    if t.call {
        // Fica na tela até a pessoa agir, como chamada recebida.
        w = w.scenario(Scenario::IncomingCall).add_button("Atender", "accept").add_button("Recusar", "reject");
    }
    if let Some(icon) = &t.icon {
        w = w.icon(icon, IconCrop::Circular, "");
    }
    if t.mark_read {
        w = w.add_button("Marcar como lida", "read");
    }
    let w = w.on_activated(move |action| {
        on_action(action_from_id(action.as_deref()));
        Ok(())
    });
    if let Err(e) = w.show() {
        eprintln!("Falha ao mostrar a notificação: {e}");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn botao_vira_acao() {
        assert_eq!(action_from_id(Some("accept")), Action::Accept);
        assert_eq!(action_from_id(Some("reject")), Action::Reject);
        assert_eq!(action_from_id(Some("read")), Action::MarkRead);
    }

    #[test]
    fn corpo_ou_desconhecido_so_abre() {
        assert_eq!(action_from_id(None), Action::Open);
        assert_eq!(action_from_id(Some("")), Action::Open);
        assert_eq!(action_from_id(Some("xyz")), Action::Open);
    }
}
