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
