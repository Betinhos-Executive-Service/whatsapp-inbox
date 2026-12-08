//! Porte de `server/connection-errors.ts` e dos textos de erro do whatsapp.ts.

pub const OFFLINE_TIMEOUT: &str = "O WhatsApp ficou sem conexão por mais de 1 minuto e a mensagem não saiu. Confira a internet e clique em Reconectar agora.";
pub const VERSION_REJECTED: &str = "O WhatsApp está recusando a versão do app (erro 405). O app segue tentando com a versão mais nova; se não voltar, atualize o app.";

fn has_any(message: &str, words: &[&str]) -> bool {
    let lower = message.to_lowercase();
    words.iter().any(|w| lower.contains(&w.to_lowercase()))
}

fn dropped(message: &str) -> bool {
    has_any(message, &["Connection Closed", "Connection Terminated", "Connection was lost", "Stream Errored", "caiu antes da confirmação", "socket hang up", "ECONNRESET"])
}

fn no_internet(message: &str) -> bool {
    has_any(message, &["ENOTFOUND", "EAI_AGAIN", "ENETUNREACH", "ETIMEDOUT", "getaddrinfo"])
}

/// Falha de envio: diz o que houve e o que fazer.
pub fn send_error_text(message: &str) -> String {
    if dropped(message) {
        return "A conexão com o WhatsApp caiu durante o envio e a mensagem não saiu. Clique em Reenviar.".into();
    }
    if no_internet(message) {
        return "Sem internet: a mensagem não saiu. Confira a conexão e clique em Reenviar.".into();
    }
    if message.eq_ignore_ascii_case("Timed Out") {
        return "O WhatsApp demorou demais para responder e a mensagem não saiu. Clique em Reenviar.".into();
    }
    message.to_owned()
}

/// Motivo da queda da conexão, pelo código (os do Baileys, que o servidor do WhatsApp também usa).
pub fn connection_error_text(code: Option<u16>, message: Option<&str>) -> Option<String> {
    if code == Some(405) {
        return Some(VERSION_REJECTED.into());
    }
    if code == Some(440) {
        return Some("Este WhatsApp foi aberto em outro computador e a conexão daqui caiu. Feche o outro e clique em Reconectar agora.".into());
    }
    if message.is_some_and(no_internet) {
        return Some("Sem internet: não foi possível falar com o WhatsApp. O app tenta de novo sozinho.".into());
    }
    if matches!(code, Some(408 | 428 | 500 | 503 | 515)) || message.is_some_and(dropped) {
        return Some("A conexão com o WhatsApp caiu. O app está reconectando sozinho.".into());
    }
    message.map(str::to_owned)
}

/// Quanto falta, arredondado para cima: "5 min", "24 h", "3 dias".
fn duration_label(secs: u64) -> String {
    let minutes = secs.div_ceil(60).max(1);
    if minutes < 60 {
        return format!("{minutes} min");
    }
    let hours = secs.div_ceil(3600);
    if hours < 48 {
        return format!("{hours} h");
    }
    format!("{} dias", secs.div_ceil(86_400))
}

/// Conta suspensa pelo WhatsApp (`<failure reason="402">` com motivo e prazo, o `TemporaryBan` da biblioteca).
/// O Baileys só entregava "Connection Failure" e o Node mostrava esse texto cru; aqui vão o motivo e o prazo.
pub fn temp_ban_text(code: i32, expire_secs: u64) -> String {
    let why = match code {
        101 => " por mensagens a muitas pessoas que não têm o número salvo",
        102 => " porque muitas pessoas bloquearam o número",
        103 => " por criar muitos grupos com pessoas que não têm o número salvo",
        104 => " por enviar a mesma mensagem a muitas pessoas",
        106 => " por muitas mensagens numa lista de transmissão",
        _ => "",
    };
    format!("O WhatsApp suspendeu este número temporariamente{why}. Ele volta a funcionar em cerca de {}; o app tenta de novo sozinho.", duration_label(expire_secs))
}

/// O WhatsApp recusou a conexão (`<failure>` que não é logout, versão recusada nem suspensão com prazo).
/// 500 e 503 são passageiros (a biblioteca reconecta sozinha) e ficam com o texto do Node; nos demais o Node
/// mostrava o "Connection Failure" cru do Baileys.
pub fn connect_failure_text(code: i32) -> String {
    if matches!(code, 500 | 503) {
        return connection_error_text(Some(code as u16), None).unwrap_or_default();
    }
    if code == 402 {
        return "O WhatsApp suspendeu este número temporariamente. O app tenta de novo sozinho.".into();
    }
    let detail = if code > 0 { format!(" (erro {code})") } else { String::new() };
    format!("O WhatsApp recusou a conexão{detail}. O app tenta de novo sozinho.")
}

/// Erro do ack em texto para a pessoa; os demais ficam só com o código.
pub fn ack_error(code: &str) -> String {
    match code {
        "463" => "O WhatsApp bloqueou o envio para este número (conta restrita para iniciar conversas).".into(),
        "479" => "O WhatsApp recusou a mensagem (sessão do aparelho desatualizada). Tente de novo em instantes.".into(),
        _ => format!("O WhatsApp recusou a mensagem (erro {code})."),
    }
}

/// PARTICIPANT_ERRORS do whatsapp.ts.
pub fn participant_error(code: &str) -> Option<&'static str> {
    Some(match code {
        "401" => "sem permissão de admin",
        "403" => "a privacidade da pessoa não deixa adicionar; mande o link de convite",
        "404" => "número sem WhatsApp",
        "408" => "saiu do grupo há pouco; mande o link de convite",
        "409" => "já está no grupo",
        "500" => "o grupo está cheio",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conta_suspensa_com_motivo_e_prazo() {
        assert_eq!(
            temp_ban_text(101, 86_400),
            "O WhatsApp suspendeu este número temporariamente por mensagens a muitas pessoas que não têm o número salvo. Ele volta a funcionar em cerca de 24 h; o app tenta de novo sozinho."
        );
        assert!(temp_ban_text(102, 300).contains("porque muitas pessoas bloquearam o número. Ele volta a funcionar em cerca de 5 min;"));
        // Motivo desconhecido: só o prazo.
        assert!(temp_ban_text(999, 3 * 86_400).starts_with("O WhatsApp suspendeu este número temporariamente. Ele volta a funcionar em cerca de 3 dias;"));
        assert_eq!(duration_label(0), "1 min");
        assert_eq!(duration_label(61), "2 min");
        assert_eq!(duration_label(3600), "1 h");
        assert_eq!(duration_label(47 * 3600), "47 h");
        assert_eq!(duration_label(48 * 3600), "2 dias");
    }

    #[test]
    fn conexao_recusada_vira_texto_na_tela() {
        // 500/503: passageiros, mesmo texto do Node (a biblioteca reconecta sozinha).
        assert_eq!(connect_failure_text(503), "A conexão com o WhatsApp caiu. O app está reconectando sozinho.");
        assert_eq!(connect_failure_text(500), connect_failure_text(503));
        // 402 sem prazo: suspensão sem o motivo.
        assert_eq!(connect_failure_text(402), "O WhatsApp suspendeu este número temporariamente. O app tenta de novo sozinho.");
        assert_eq!(connect_failure_text(409), "O WhatsApp recusou a conexão (erro 409). O app tenta de novo sozinho.");
        // `<failure>` sem motivo (Unknown(0) na biblioteca): sem "erro 0".
        assert_eq!(connect_failure_text(0), "O WhatsApp recusou a conexão. O app tenta de novo sozinho.");
    }
}
