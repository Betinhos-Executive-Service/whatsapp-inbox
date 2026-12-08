//! Regras das páginas das contas (permissão de mídia, downloads) e da volta da suspensão: funções
//! puras, para testar.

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

/// Intervalo em que a thread confere o relógio, e a folga acima dele que só a suspensão explica.
pub const RESUME_TICK_MS: u64 = 5_000;
const RESUME_GAP_MS: u64 = 30_000;

/// Voltou da suspensão: o relógio andou bem mais que o intervalo em que a thread dormiu (com o
/// computador dormindo ela não roda). Relógio acertado para trás não conta.
pub fn slept(last_ms: u64, now_ms: u64) -> bool {
    now_ms.saturating_sub(last_ms) > RESUME_TICK_MS + RESUME_GAP_MS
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
    fn resume_is_a_big_clock_jump() {
        let t = 1_700_000_000_000;
        assert!(!slept(t, t + RESUME_TICK_MS));
        assert!(!slept(t, t + RESUME_TICK_MS + 20_000)); // thread atrasada, não suspensão
        assert!(slept(t, t + 40_000));
        assert!(slept(t, t + 8 * 3_600_000)); // a noite toda
        assert!(!slept(t, t - 3_600_000)); // relógio acertado para trás
    }

    #[test]
    fn own_origin_needs_port() {
        assert!(own_origin(&u("http://127.0.0.1:4100/api/backup"), Some(4100)));
        assert!(!own_origin(&u("http://127.0.0.1:4100/"), None));
        assert!(!own_origin(&u("blob:http://127.0.0.1:4100/abc"), Some(4100)));
        assert!(!own_origin(&u("data:text/plain,oi"), Some(4100)));
    }
}
