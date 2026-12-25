//! Regras das páginas das contas (permissão de mídia, downloads) e da volta da suspensão: funções
//! puras, para testar.

use tauri::webview::{PermissionKind, PermissionResponse};

/// Endereço do servidor local desta conta (`http://127.0.0.1:<porta>`). Página de erro (sem porta) não conta.
pub fn own_origin(url: &url::Url, port: Option<u16>) -> bool {
    port.is_some_and(|p| local_origin(url, &[p]))
}

/// Endereço do servidor local de QUALQUER uma das contas (`ports`): o download passa por um tratador que
/// no Linux é compartilhado entre as páginas, então não dá para saber de qual conta ele veio.
pub fn local_origin(url: &url::Url, ports: &[u16]) -> bool {
    url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && url.port().is_some_and(|p| ports.contains(&p))
}

/// Microfone e câmera (gravar áudio) sem perguntar só para a página local da própria conta; qualquer
/// outro endereço é negado. As demais permissões seguem o padrão do WebView.
pub fn media_permission(kind: PermissionKind, url: Option<&url::Url>, port: Option<u16>) -> PermissionResponse {
    if !matches!(kind, PermissionKind::Microphone | PermissionKind::Camera) {
        return PermissionResponse::Default;
    }
    if url.is_some_and(|u| own_origin(u, port)) { PermissionResponse::Allow } else { PermissionResponse::Deny }
}

/// Com o app bloqueado só passa o que não toca em conversa nem em conta: atualização do app, selo da barra de
/// tarefas e o que as páginas pedem ao abrir. O resto é descartado em silêncio (quem chama recebe nulo, não erro).
pub fn allowed_while_locked(channel: &str) -> bool {
    channel.starts_with("update:") || matches!(channel, "app:info" | "app:unread" | "app:focus" | "account:info" | "rail:ready" | "rail:badge")
}

/// Intervalo em que a thread confere os relógios, e a folga acima dele que só a suspensão explica.
pub const RESUME_TICK_MS: u64 = 5_000;
const RESUME_GAP_MS: u64 = 30_000;

/// Voltou da suspensão: entre duas leituras, o relógio que conta o sono (`boot`) andou bem mais que o que
/// não conta (`awake`). Cada leitura é `(boot_ms, awake_ms)` de `platform::sleep_clocks`. Não usa a hora
/// de parede: acerto de NTP ou mudança manual da hora não pode reconectar todas as contas. Thread
/// atrasada anda nos dois relógios por igual e não conta.
pub fn slept(last: (u64, u64), now: (u64, u64)) -> bool {
    let boot = now.0.saturating_sub(last.0);
    let awake = now.1.saturating_sub(last.1);
    boot.saturating_sub(awake) > RESUME_GAP_MS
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
    fn bloqueado_descarta_acoes() {
        for c in ["media:open", "media:copy-files", "media:copy-image", "media:warm", "chat:export", "app:open-url", "app:take-link", "account:add", "account:rename", "shortcut", "rail:select", "rail:menu", "rail:add", "novo:canal"] {
            assert!(!allowed_while_locked(c), "{c}");
        }
        for c in ["update:get", "update:install", "app:info", "account:info", "rail:ready", "rail:badge"] {
            assert!(allowed_while_locked(c), "{c}");
        }
    }

    #[test]
    fn resume_is_sleep_clock_gap() {
        let t = (1_000_000, 500_000);
        // Passo normal e thread atrasada: os dois relógios andam juntos.
        assert!(!slept(t, (t.0 + RESUME_TICK_MS, t.1 + RESUME_TICK_MS)));
        assert!(!slept(t, (t.0 + 60_000, t.1 + 60_000)));
        // Dormiu 40 s, 8 h: só o relógio do boot anda.
        assert!(slept(t, (t.0 + 45_000, t.1 + RESUME_TICK_MS)));
        assert!(slept(t, (t.0 + 8 * 3_600_000, t.1 + RESUME_TICK_MS)));
        // Dormiu pouco (abaixo da folga): não reconecta.
        assert!(!slept(t, (t.0 + 20_000, t.1 + RESUME_TICK_MS)));
        // Hora de parede mudada não aparece aqui: relógios sem salto não disparam.
        assert!(!slept(t, t));
        // Leitura que andou para trás não conta.
        assert!(!slept(t, (t.0 - 10, t.1 - 10)));
    }

    #[test]
    fn local_origin_matches_any_account_port() {
        let ports = [4100, 4200];
        assert!(local_origin(&u("http://127.0.0.1:4100/api/backup"), &ports));
        assert!(local_origin(&u("http://127.0.0.1:4200/media/x"), &ports));
        assert!(!local_origin(&u("http://127.0.0.1:4300/"), &ports));
        assert!(!local_origin(&u("http://127.0.0.1:4100/"), &[]));
        assert!(!local_origin(&u("https://127.0.0.1:4100/"), &ports));
        assert!(!local_origin(&u("http://localhost:4100/"), &ports));
        assert!(!local_origin(&u("blob:http://127.0.0.1:4100/abc"), &ports));
    }

    #[test]
    fn own_origin_needs_port() {
        assert!(own_origin(&u("http://127.0.0.1:4100/api/backup"), Some(4100)));
        assert!(!own_origin(&u("http://127.0.0.1:4100/"), None));
        assert!(!own_origin(&u("blob:http://127.0.0.1:4100/abc"), Some(4100)));
        assert!(!own_origin(&u("data:text/plain,oi"), Some(4100)));
    }
}
