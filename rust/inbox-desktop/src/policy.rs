//! Regras das páginas das contas (permissão de mídia, downloads): funções puras, para testar.

use tauri::webview::{PermissionKind, PermissionResponse};

/// Endereço do servidor local desta conta (`http://127.0.0.1:<porta>`). Página de erro (sem porta) não conta.
pub fn own_origin(url: &url::Url, port: Option<u16>) -> bool {
    port.is_some() && url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && url.port() == port
}

/// Microfone e câmera (gravar áudio) sem perguntar só para a página local da própria conta; qualquer
/// outro endereço é negado. As demais permissões seguem o padrão do WebView.
pub fn media_permission(kind: PermissionKind, url: Option<&url::Url>, port: Option<u16>) -> PermissionResponse {
    if !matches!(kind, PermissionKind::Microphone | PermissionKind::Camera) {
        return PermissionResponse::Default;
    }
    if url.is_some_and(|u| own_origin(u, port)) { PermissionResponse::Allow } else { PermissionResponse::Deny }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> url::Url {
        s.parse().unwrap()
    }

    #[test]
    fn media_only_for_own_local_page() {
        let mic = PermissionKind::Microphone;
        let own = u("http://127.0.0.1:4100/");
        assert_eq!(media_permission(mic, Some(&own), Some(4100)), PermissionResponse::Allow);
        assert_eq!(media_permission(PermissionKind::Camera, Some(&u("http://127.0.0.1:4100/chat?x=1")), Some(4100)), PermissionResponse::Allow);
        // Outra conta (outra porta), site externo, https ou localhost no lugar do IP: nega.
        assert_eq!(media_permission(mic, Some(&u("http://127.0.0.1:4200/")), Some(4100)), PermissionResponse::Deny);
        assert_eq!(media_permission(mic, Some(&u("https://example.com/")), Some(4100)), PermissionResponse::Deny);
        assert_eq!(media_permission(mic, Some(&u("https://127.0.0.1:4100/")), Some(4100)), PermissionResponse::Deny);
        assert_eq!(media_permission(mic, Some(&u("http://localhost:4100/")), Some(4100)), PermissionResponse::Deny);
        // Página de erro (sem servidor) e URL desconhecida: nega.
        assert_eq!(media_permission(mic, Some(&u("http://tauri.localhost/erro.html")), None), PermissionResponse::Deny);
        assert_eq!(media_permission(mic, None, Some(4100)), PermissionResponse::Deny);
        // O resto fica com o WebView.
        assert_eq!(media_permission(PermissionKind::Geolocation, Some(&own), Some(4100)), PermissionResponse::Default);
        assert_eq!(media_permission(PermissionKind::Notifications, Some(&u("https://example.com/")), Some(4100)), PermissionResponse::Default);
    }

    #[test]
    fn own_origin_needs_port() {
        assert!(own_origin(&u("http://127.0.0.1:4100/api/backup"), Some(4100)));
        assert!(!own_origin(&u("http://127.0.0.1:4100/"), None));
        assert!(!own_origin(&u("blob:http://127.0.0.1:4100/abc"), Some(4100)));
        assert!(!own_origin(&u("data:text/plain,oi"), Some(4100)));
    }
}
