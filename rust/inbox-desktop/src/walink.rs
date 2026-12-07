//! Links "abrir conversa" do WhatsApp (porte de `desktop/wa-link.ts`): viram número + texto para
//! abrir a conversa com o rascunho preenchido. Nunca envia nada: o texto só vai para a caixa de digitação.

use serde::Serialize;
use url::Url;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct WaLink {
    pub phone: String,
    pub text: String,
}

/// Esquemas que o app registra no sistema.
pub const LINK_SCHEMES: [&str; 2] = ["whatsapp", "whatsapp-inbox"];
const WEB_HOSTS: [&str; 4] = ["api.whatsapp.com", "web.whatsapp.com", "wa.me", "www.wa.me"];

fn query(url: &Url, key: &str) -> Option<String> {
    url.query_pairs().find(|(k, _)| k == key).map(|(_, v)| v.into_owned())
}

/// Lê um link de conversa; None quando não é um link desses ou não traz número.
pub fn parse(raw: &str) -> Option<WaLink> {
    let url = Url::parse(raw.trim()).ok()?;
    let scheme = url.scheme().to_lowercase();
    let phone = if LINK_SCHEMES.contains(&scheme.as_str()) {
        // whatsapp://send?phone=... (host "send") ou whatsapp://send/?phone=...
        let host_ok = url.host_str().is_some_and(|h| h.eq_ignore_ascii_case("send"));
        if !host_ok && url.path().trim_matches('/').to_lowercase() != "send" {
            return None;
        }
        query(&url, "phone")
    } else if scheme == "https" || scheme == "http" {
        let host = url.host_str()?.to_lowercase();
        if !WEB_HOSTS.contains(&host.as_str()) {
            return None;
        }
        let path = url.path().trim_matches('/').to_string();
        if host.ends_with("wa.me") {
            Some(path)
        } else if path.eq_ignore_ascii_case("send") {
            query(&url, "phone")
        } else {
            return None;
        }
    } else {
        return None;
    };
    let digits: String = phone.unwrap_or_default().chars().filter(char::is_ascii_digit).collect();
    if digits.len() < 8 || digits.len() > 15 {
        return None;
    }
    Some(WaLink { phone: digits, text: query(&url, "text").unwrap_or_default() })
}

/// Primeiro link de conversa na linha de comando (o Windows passa o link como argumento).
pub fn from_argv(argv: &[String]) -> Option<WaLink> {
    argv.iter().find_map(|a| parse(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_forms() {
        let want = Some(WaLink { phone: "5511999998888".into(), text: "oi tudo bem".into() });
        assert_eq!(parse("whatsapp://send?phone=+55 11 99999-8888&text=oi%20tudo%20bem"), want);
        assert_eq!(parse("https://wa.me/5511999998888?text=oi+tudo+bem"), want);
        assert_eq!(parse("https://api.whatsapp.com/send?phone=5511999998888&text=oi%20tudo%20bem"), want);
        assert_eq!(parse("whatsapp-inbox://send/?phone=5511999998888").unwrap().text, "");
    }

    #[test]
    fn rejects_the_rest() {
        assert_eq!(parse("https://example.com/send?phone=5511999998888"), None);
        assert_eq!(parse("whatsapp://send?phone=123"), None);
        assert_eq!(parse("whatsapp://other?phone=5511999998888"), None);
        assert_eq!(parse("nada"), None);
        assert!(from_argv(&["app.exe".into(), "--hidden".into(), "wa.me/5511999998888".into()]).is_none());
        assert!(from_argv(&["app.exe".into(), "https://wa.me/5511999998888".into()]).is_some());
    }
}
