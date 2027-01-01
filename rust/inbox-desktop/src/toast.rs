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
    /// Windows: conta e conversa (vão para Group e Tag). Todo toast com dado de conversa leva a conta: é por
    /// ela que o bloqueio o retira. O toast novo da conversa substitui o anterior
    /// e `remove` tira os dela da Central de Ações.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub chat: Option<(String, String)>,
    /// Linux: id do toast anterior da mesma conversa, que este substitui.
    #[cfg_attr(windows, allow(dead_code))]
    pub replace: Option<u32>,
    /// Chamada recebida: botões "Atender" e "Recusar" no lugar de "Marcar como lida", sem som do
    /// sistema (o app já toca o toque) e sem sumir sozinho onde a plataforma permite.
    pub call: bool,
}

impl Toast {
    /// Versão para o app bloqueado: só o título genérico, sem nome, texto, foto nem botão. A conversa (`chat`)
    /// continua, porque só serve para substituir e retirar o toast e não aparece na tela.
    pub fn anonymous(self, title: &str, app_icon: PathBuf) -> Self {
        Self { title: title.into(), body: String::new(), icon: Some(app_icon), urgent: false, mark_read: false, reply: false, call: false, ..self }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Open,
    MarkRead,
    Accept,
    Reject,
    /// Texto escrito no campo "Responder…" (só Windows).
    #[cfg_attr(not(windows), allow(dead_code))]
    Reply(String),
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

/// Retira o toast de uma chamada que acabou.
///
/// Linux: fecha pelo id. A API do notify-rust só fecha pelo handle, que a thread de espera do clique
/// consome; então o mesmo id é reenviado com tempo mínimo, que o servidor de notificações dispensa
/// (melhor esforço, não verificado em todos os ambientes de desktop).
#[cfg(unix)]
pub fn close_call(_account: &str, _call_id: &str, id: u32) {
    if id == 0 {
        return;
    }
    use notify_rust::{Notification, Timeout};
    let _ = Notification::new().appname("WhatsApp Inbox").summary(" ").id(id).timeout(Timeout::Milliseconds(1)).show();
}

/// Windows: o toast da chamada leva Tag = id da chamada e Group = conta (`Toast::chat`); sai da tela e
/// da Central de Ações pelo `History`.
#[cfg(windows)]
pub fn close_call(account: &str, call_id: &str, _id: u32) {
    remove(account, Some(call_id));
}

#[cfg(windows)]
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
    let Ok(history) = ToastNotificationManager::History() else { return };
    // Sem toast com essa tag a chamada não faz nada; erro aqui não tem a quem avisar.
    let _ = match jid {
        Some(jid) => {
            let (tag, group) = tag_group(account, jid);
            history.RemoveGroupedTagWithId(&HSTRING::from(tag), &HSTRING::from(group), &app)
        }
        None => {
            // Avisos de versão anterior, que gravava a conta sem hash.
            let _ = history.RemoveGroupWithId(&HSTRING::from(account), &app);
            history.RemoveGroupWithId(&HSTRING::from(short_hash(account)), &app)
        }
    };
}

/// Tag e Group do toast no Windows (até 64 caracteres cada): Tag = conversa (ou id da chamada), Group = conta.
#[cfg(any(windows, test))]
fn tag_group(account: &str, jid: &str) -> (String, String) {
    (short_hash(jid), short_hash(account))
}

/// Hash curto e estável: o Windows guarda Tag e Group fora do app, e o número do contato não vai para lá.
#[cfg(any(windows, test))]
fn short_hash(s: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(s.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

#[cfg(any(windows, test))]
fn action_of(arguments: &str, reply: Option<String>) -> Action {
    match arguments {
        "reply" => Action::Reply(reply.unwrap_or_default()),
        id => action_from_id(Some(id)),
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
/// Chamada: cenário de chamada recebida (fica na tela até a pessoa agir), Atender/Recusar e sem som
/// (o app já toca o toque).
#[cfg(any(windows, test))]
fn xml(t: &Toast) -> String {
    let scenario = if t.call { " scenario=\"incomingCall\"" } else { "" };
    let mut x = format!("<toast{scenario}><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text>", escape(&t.title), escape(&t.body));
    if let Some(src) = t.icon.as_deref().and_then(|p| url::Url::from_file_path(p).ok()) {
        x += &format!("<image placement=\"appLogoOverride\" hint-crop=\"circle\" src=\"{}\"/>", escape(src.as_str()));
    }
    x += "</binding></visual>";
    if t.call || t.reply || t.mark_read {
        x += "<actions>";
        if t.call {
            x += "<action content=\"Atender\" arguments=\"accept\"/>";
            x += "<action content=\"Recusar\" arguments=\"reject\"/>";
        }
        if t.reply {
            x += "<input id=\"reply\" type=\"text\" placeHolderContent=\"Responder…\"/>";
            x += "<action content=\"Responder\" arguments=\"reply\" hint-inputId=\"reply\"/>";
        }
        if t.mark_read {
            x += "<action content=\"Marcar como lida\" arguments=\"read\"/>";
        }
        x += "</actions>";
    }
    if t.silent || t.call {
        x += "<audio silent=\"true\"/>";
    }
    x + "</toast>"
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
            call: false,
        }
    }

    #[test]
    fn tag_identifica_a_conversa_sem_mostrar_o_numero() {
        let jid = "5511999999999@s.whatsapp.net";
        let (tag, group) = tag_group("principal", jid);
        assert!(tag.len() == 32 && group.len() == 32 && !tag.contains("5511999999999"));
        // Mesma conversa, mesmo par (o toast novo substitui o anterior); outra conversa ou conta, outro par.
        assert_eq!(tag_group("principal", jid), (tag.clone(), group.clone()));
        assert_ne!(tag_group("principal", "x@g.us").0, tag);
        assert_ne!(tag_group("a1b2c3d4", jid).1, group);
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
    fn bloqueado_so_mostra_nova_mensagem() {
        for t in [toast(), Toast { call: true, urgent: true, ..toast() }] {
            let t = t.anonymous("Nova mensagem", PathBuf::from("/app/icone.png"));
            assert_eq!(
                xml(&t),
                "<toast><visual><binding template=\"ToastGeneric\"><text>Nova mensagem</text><text></text><image placement=\"appLogoOverride\" hint-crop=\"circle\" src=\"file:///app/icone.png\"/></binding></visual><audio silent=\"true\"/></toast>"
            );
            // Os campos que o D-Bus usa no Linux.
            assert!(t.body.is_empty() && !t.urgent && !t.mark_read && !t.call);
        }
    }

    #[test]
    fn activation_arguments() {
        assert_eq!(action_of("", None), Action::Open);
        assert_eq!(action_of("read", None), Action::MarkRead);
        assert_eq!(action_of("reply", Some("Chego às 9h".into())), Action::Reply("Chego às 9h".into()));
        assert_eq!(action_of("reply", None), Action::Reply(String::new()));
        assert_eq!(action_of("accept", None), Action::Accept);
        assert_eq!(action_of("reject", None), Action::Reject);
    }

    #[test]
    fn xml_call_is_incoming_call_silent_with_accept_reject() {
        let x = xml(&Toast { call: true, silent: false, reply: false, mark_read: false, ..toast() });
        assert!(x.starts_with("<toast scenario=\"incomingCall\"><visual>"), "{x}");
        assert!(x.contains("<action content=\"Atender\" arguments=\"accept\"/><action content=\"Recusar\" arguments=\"reject\"/>"), "{x}");
        assert!(!x.contains("arguments=\"read\"") && !x.contains("<input"), "{x}");
        assert!(x.ends_with("<audio silent=\"true\"/></toast>"), "{x}");
        assert!(xml(&toast()).starts_with("<toast><visual>"));
    }
}
