//! JIDs como texto, com as mesmas regras do Baileys (`jidNormalizedUser`, `isPnUser`, `isLidUser`, `isJidGroup`).

/// Número de telefone (`...@s.whatsapp.net`).
pub fn is_pn(jid: &str) -> bool {
    jid.ends_with("@s.whatsapp.net")
}

/// Identificador anônimo do WhatsApp (`...@lid`).
pub fn is_lid(jid: &str) -> bool {
    jid.ends_with("@lid")
}

pub fn is_group(jid: &str) -> bool {
    jid.ends_with("@g.us")
}

/// Conversas individuais e grupos; status, listas e canais ficam de fora.
pub fn is_conversation(jid: &str) -> bool {
    is_pn(jid) || is_lid(jid) || is_group(jid)
}

/// Sem aparelho (`:12`) nem agente (`_1`); `c.us` vira `s.whatsapp.net`.
pub fn normalized(jid: &str) -> String {
    let Some((user, server)) = jid.split_once('@') else { return jid.to_owned() };
    let user = user.split(':').next().unwrap_or(user);
    let user = user.split('_').next().unwrap_or(user);
    let server = if server == "c.us" { "s.whatsapp.net" } else { server };
    format!("{user}@{server}")
}

/// Parte antes do `@`.
pub fn user(jid: &str) -> &str {
    jid.split('@').next().unwrap_or(jid)
}

/// "Fulano, Beltrano e Sicrano"; vazio vira "alguém".
pub fn join_names(names: &[String]) -> String {
    match names {
        [] => "alguém".into(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} e {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normaliza_como_o_baileys() {
        assert_eq!(normalized("5511999:12@s.whatsapp.net"), "5511999@s.whatsapp.net");
        assert_eq!(normalized("123_1:3@lid"), "123@lid");
        assert_eq!(normalized("5511@c.us"), "5511@s.whatsapp.net");
        assert_eq!(normalized("1203-1@g.us"), "1203-1@g.us");
        assert!(is_conversation("1@lid") && is_conversation("1@g.us") && !is_conversation("status@broadcast"));
    }

    #[test]
    fn junta_nomes() {
        let n = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(join_names(&[]), "alguém");
        assert_eq!(join_names(&n(&["Ana"])), "Ana");
        assert_eq!(join_names(&n(&["Ana", "Bia", "Caio"])), "Ana, Bia e Caio");
    }
}
