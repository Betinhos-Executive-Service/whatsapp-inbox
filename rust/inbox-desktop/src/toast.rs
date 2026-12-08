//! Notificação nativa. Linux: D-Bus (notify-rust, com ação de clique). Windows: toast do WinRT montado
//! aqui (crate `windows`), que entrega o clique e a resposta ao app (o plugin de notificação do Tauri
//! não entrega) e usa Tag/Group para substituir e apagar os toasts de uma conversa.

use std::path::PathBuf;

pub struct Toast {
    pub title: String,
    pub body: String,
    pub icon: Option<PathBuf>,
    pub silent: bool,
    #[cfg_attr(windows, allow(dead_code))]
    pub urgent: bool,
    /// Botão "Marcar como lida" além do clique no corpo.
    pub mark_read: bool,
    /// Windows: campo "Responder…" (o D-Bus não tem resposta no toast).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub reply: bool,
    /// Windows: conta e conversa (vão para Group e Tag). O toast novo da conversa substitui o anterior
    /// e `remove` tira os dela da Central de Ações.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub chat: Option<(String, String)>,
    /// Linux: id do toast anterior da mesma conversa, que este substitui.
    #[cfg_attr(windows, allow(dead_code))]
    pub replace: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Open,
    MarkRead,
    /// Texto escrito no campo "Responder…" (só Windows).
    #[cfg_attr(not(windows), allow(dead_code))]
    Reply(String),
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

/// Linux: o toast é substituído pelo da mensagem seguinte (`replace`) ou some sozinho.
#[cfg(unix)]
pub fn remove(_account: &str, _jid: Option<&str>) {}

#[cfg(windows)]
pub fn show(t: Toast, on_action: impl Fn(Action) + Send + 'static) -> Option<u32> {
    if let Err(e) = show_windows(&t, on_action) {
        eprintln!("Falha ao mostrar a notificação: {e}");
    }
    None
}

#[cfg(windows)]
fn show_windows(t: &Toast, on_action: impl Fn(Action) + Send + 'static) -> windows::core::Result<()> {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::{IPropertyValue, TypedEventHandler};
    use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};
    use windows::core::{HSTRING, IInspectable, Interface};

    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml(t)))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    if let Some((account, jid)) = &t.chat {
        let (tag, group) = tag_group(account, jid);
        toast.SetTag(&HSTRING::from(tag))?;
        toast.SetGroup(&HSTRING::from(group))?;
    }
    let handler = TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, args| {
        let Ok(args) = args.ok().and_then(|a| a.cast::<ToastActivatedEventArgs>()) else { return Ok(()) };
        let arguments = args.Arguments().map(|a| a.to_string()).unwrap_or_default();
        // O campo de texto chega em UserInput, pela id do <input>.
        let reply = args
            .UserInput()
            .and_then(|input| input.Lookup(&HSTRING::from("reply")))
            .and_then(|v| v.cast::<IPropertyValue>())
            .and_then(|v| v.GetString())
            .map(|s| s.to_string())
            .ok();
        on_action(action_of(&arguments, reply));
        Ok(())
    });
    toast.Activated(&handler)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)
}

/// Tira da Central de Ações os toasts da conversa (com `jid`) ou de toda a conta (sem).
#[cfg(windows)]
pub fn remove(account: &str, jid: Option<&str>) {
    use windows::UI::Notifications::ToastNotificationManager;
    use windows::core::HSTRING;
    let app = HSTRING::from(APP_ID);
    // Sem toast com essa tag a chamada não faz nada; erro aqui não tem a quem avisar.
    let _ = ToastNotificationManager::History().and_then(|h| match jid {
        Some(jid) => {
            let (tag, group) = tag_group(account, jid);
            h.RemoveGroupedTagWithId(&HSTRING::from(tag), &HSTRING::from(group), &app)
        }
        None => h.RemoveGroupWithId(&HSTRING::from(fit64(account)), &app),
    });
}

/// Tag e Group do toast no Windows (até 64 caracteres cada): Tag = conversa, Group = conta.
#[cfg(any(windows, test))]
fn tag_group(account: &str, jid: &str) -> (String, String) {
    (fit64(jid), fit64(account))
}

/// Texto que passa de 64 caracteres vira um hash curto e estável.
#[cfg(any(windows, test))]
fn fit64(s: &str) -> String {
    use sha2::{Digest, Sha256};
    if s.chars().count() <= 64 { s.to_string() } else { Sha256::digest(s.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect() }
}

#[cfg(any(windows, test))]
fn action_of(arguments: &str, reply: Option<String>) -> Action {
    match arguments {
        "read" => Action::MarkRead,
        "reply" => Action::Reply(reply.unwrap_or_default()),
        _ => Action::Open,
    }
}

/// Também descarta o que o XML 1.0 não admite (controles exceto \t \n \r, U+FFFE e U+FFFF): um `\u{0}` ou
/// `\u{1b}` no texto de uma mensagem faz o `LoadXml` falhar e o toast some.
#[cfg(any(windows, test))]
fn escape(s: &str) -> String {
    let s: String = s.chars().filter(|c| !matches!(c, '\0'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\u{fffe}' | '\u{ffff}')).collect();
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// XML do toast (ToastGeneric): título, texto, foto recortada em círculo, campo de resposta e botões.
#[cfg(any(windows, test))]
fn xml(t: &Toast) -> String {
    let mut x = format!("<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text>", escape(&t.title), escape(&t.body));
    if let Some(src) = t.icon.as_deref().and_then(|p| url::Url::from_file_path(p).ok()) {
        x += &format!("<image placement=\"appLogoOverride\" hint-crop=\"circle\" src=\"{}\"/>", escape(src.as_str()));
    }
    x += "</binding></visual>";
    if t.reply || t.mark_read {
        x += "<actions>";
        if t.reply {
            x += "<input id=\"reply\" type=\"text\" placeHolderContent=\"Responder…\"/>";
            x += "<action content=\"Responder\" arguments=\"reply\" hint-inputId=\"reply\"/>";
        }
        if t.mark_read {
            x += "<action content=\"Marcar como lida\" arguments=\"read\"/>";
        }
        x += "</actions>";
    }
    if t.silent {
        x += "<audio silent=\"true\"/>";
    }
    x + "</toast>"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_drops_xml_invalid_controls() {
        assert_eq!(escape("a\u{0}b\u{1b}c\u{8}d\u{b}e\u{c}f\u{1f}g\u{fffe}h"), "abcdefgh");
        assert_eq!(escape("a\tb\nc\rd"), "a\tb\nc\rd");
        assert_eq!(escape("<a & \"b\">\u{7}"), "&lt;a &amp; &quot;b&quot;&gt;");
    }

    fn toast() -> Toast {
        Toast {
            title: "Ana & Bia <grupo>".into(),
            body: "oi \"tudo\" bem?".into(),
            icon: Some(PathBuf::from("/dados/avatars/ab cd.jpg")),
            silent: true,
            urgent: false,
            mark_read: true,
            reply: true,
            chat: Some(("principal".into(), "5511999999999@s.whatsapp.net".into())),
            replace: None,
        }
    }

    #[test]
    fn tag_is_chat_and_group_is_account() {
        let (tag, group) = tag_group("principal", "5511999999999@s.whatsapp.net");
        assert_eq!(tag, "5511999999999@s.whatsapp.net");
        assert_eq!(group, "principal");
        // Mesma conversa, mesmo par (o toast novo substitui o anterior); outra conta, outro grupo.
        assert_eq!(tag_group("a1b2c3d4", "x@g.us"), ("x@g.us".to_string(), "a1b2c3d4".to_string()));
        let long = format!("{}@lid", "9".repeat(70));
        let (tag, _) = tag_group("principal", &long);
        assert_eq!(tag.len(), 32);
        assert_eq!(tag, tag_group("principal", &long).0);
        assert_ne!(tag, tag_group("principal", &format!("{}@lid", "8".repeat(70))).0);
    }

    #[test]
    fn xml_escapes_and_has_reply() {
        let x = xml(&toast());
        assert!(x.contains("<text>Ana &amp; Bia &lt;grupo&gt;</text><text>oi &quot;tudo&quot; bem?</text>"), "{x}");
        assert!(x.contains("src=\"file:///dados/avatars/ab%20cd.jpg\""), "{x}");
        assert!(x.contains("hint-crop=\"circle\""));
        assert!(x.contains("<input id=\"reply\" type=\"text\" placeHolderContent=\"Responder…\"/>"));
        assert!(x.contains("hint-inputId=\"reply\""));
        assert!(x.contains("arguments=\"read\""));
        assert!(x.ends_with("<audio silent=\"true\"/></toast>"));
        let plain = xml(&Toast { reply: false, mark_read: false, silent: false, icon: None, ..toast() });
        assert!(!plain.contains("<actions>") && !plain.contains("<audio") && !plain.contains("<image"), "{plain}");
    }

    #[test]
    fn activation_arguments() {
        assert_eq!(action_of("", None), Action::Open);
        assert_eq!(action_of("read", None), Action::MarkRead);
        assert_eq!(action_of("reply", Some("Chego às 9h".into())), Action::Reply("Chego às 9h".into()));
        assert_eq!(action_of("reply", None), Action::Reply(String::new()));
    }
}
