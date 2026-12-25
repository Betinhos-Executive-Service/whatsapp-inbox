//! Verificador de senha e espera entre tentativas, sem saber o que a senha protege: o bloqueio do app
//! (`lock.rs`) e as conversas trancadas (`chat_lock.rs`). A senha nunca é guardada: fica só sal + PBKDF2-HMAC-SHA256 + rodadas.

use std::num::NonZeroU32;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use rand::Rng;
use ring::pbkdf2;
use serde::{Deserialize, Serialize};

const MIN_CHARS: usize = 6;
/// Recomendação atual da OWASP para PBKDF2-HMAC-SHA256. Muda só para senhas novas: as rodadas vão gravadas.
const ROUNDS: u32 = 600_000;
const MAX_WAIT_MS: u64 = 60_000;

pub fn long_enough(text: &str) -> bool {
    text.chars().count() >= MIN_CHARS
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Verifier {
    rounds: u32,
    salt: String,
    hash: String,
}

impl Verifier {
    /// Lento de propósito (dezenas de ms): chame fora das threads do tokio.
    pub fn new(password: &str) -> Self {
        let salt: [u8; 16] = rand::rng().random();
        let mut hash = [0u8; 32];
        pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, NonZeroU32::new(ROUNDS).unwrap(), &salt, password.as_bytes(), &mut hash);
        Self { rounds: ROUNDS, salt: B64.encode(salt), hash: B64.encode(hash) }
    }

    /// Partes decodificadas; `None` se o conteúdo não é um verificador válido.
    fn parts(&self) -> Option<(NonZeroU32, Vec<u8>, Vec<u8>)> {
        let rounds = NonZeroU32::new(self.rounds)?;
        let (salt, hash) = (B64.decode(&self.salt).ok()?, B64.decode(&self.hash).ok()?);
        (salt.len() == 16 && hash.len() == 32).then_some((rounds, salt, hash))
    }

    pub fn is_valid(&self) -> bool {
        self.parts().is_some()
    }

    /// Compara em tempo constante (`ring`). Lento como `new`.
    pub fn matches(&self, password: &str) -> bool {
        self.parts().is_some_and(|(rounds, salt, hash)| pbkdf2::verify(pbkdf2::PBKDF2_HMAC_SHA256, rounds, &salt, password.as_bytes(), &hash).is_ok())
    }
}

/// Erros seguidos e o prazo da próxima tentativa: 1 s depois do 1º erro, dobrando até 1 minuto. O relógio (ms)
/// vem de quem chama e tem de ser monotônico: mexer na hora do computador não pode encurtar a espera.
#[derive(Default)]
pub struct Tries {
    failures: u32,
    retry_at: u64,
}

impl Tries {
    /// Retoma os erros guardados: a espera vale de novo a partir de agora, e reabrir o app não a zera.
    pub fn resume(failures: u32, now: u64) -> Self {
        Self { failures, retry_at: now + wait_after(failures) }
    }

    /// Quanto falta para poder tentar; `None` = pode.
    pub fn wait(&self, now: u64) -> Option<u64> {
        self.retry_at.checked_sub(now).filter(|ms| *ms > 0)
    }

    pub fn fail(&mut self, now: u64) -> u32 {
        *self = Self::resume(self.failures.saturating_add(1), now);
        self.failures
    }
}

fn wait_after(failures: u32) -> u64 {
    match failures {
        0 => 0,
        n => (1000u64 << (n - 1).min(10)).min(MAX_WAIT_MS),
    }
}

/// Senha gerada na hora, para os testes daqui e do bloqueio: o CodeQL acusa senha fixa no código.
#[cfg(test)]
pub(crate) fn test_password() -> String {
    rand::rng().sample_iter(rand::distr::Alphanumeric).take(16).map(char::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aceita_a_certa_e_recusa_a_errada() {
        // Acento e espaço fazem parte do caso.
        let right = format!("{} ção", test_password());
        let v = Verifier::new(&right);
        assert!(v.matches(&right));
        let wrongs = [right.replace("ção", "cao"), right.to_uppercase(), format!("{right} "), String::new()];
        for (i, wrong) in wrongs.iter().enumerate() {
            assert!(!v.matches(wrong), "variação {i}");
        }
    }

    #[test]
    fn minimo_conta_caracteres_e_nao_bytes() {
        let six: String = format!("ção{}", test_password()).chars().take(6).collect();
        let five: String = six.chars().take(5).collect();
        assert!(long_enough(&six) && !long_enough(&five));
    }

    #[test]
    fn sal_muda_e_rodadas_ficam_gravadas() {
        let same = test_password();
        let (a, b) = (Verifier::new(&same), Verifier::new(&same));
        assert!(a.salt != b.salt && a.hash != b.hash);
        let text = serde_json::to_string(&a).unwrap();
        assert!(text.contains("\"rounds\":600000") && !text.contains(&same), "grava as rodadas e nunca a senha");
        // Verificador antigo, com outro número de rodadas, continua conferindo.
        let before = test_password();
        let mut hash = [0u8; 32];
        pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, NonZeroU32::new(1000).unwrap(), &[7; 16], before.as_bytes(), &mut hash);
        let old = Verifier { rounds: 1000, salt: B64.encode([7; 16]), hash: B64.encode(hash), ..a };
        assert!(old.matches(&before) && !old.matches(&same));
    }

    #[test]
    fn verificador_estragado_nunca_confere() {
        let right = test_password();
        let ok = Verifier::new(&right);
        for bad in [
            Verifier { rounds: 0, ..ok.clone() },
            Verifier { hash: String::new(), ..ok.clone() },
            Verifier { salt: "***".into(), ..ok.clone() },
        ] {
            assert!(!bad.is_valid() && !bad.matches(&right) && !bad.matches(&String::new()));
        }
    }

    #[test]
    fn espera_cresce_ate_um_minuto() {
        let mut t = Tries::default();
        assert_eq!(t.wait(0), None);
        let mut now = 0;
        let mut waits = Vec::new();
        for _ in 0..8 {
            t.fail(now);
            let w = t.wait(now).unwrap();
            assert_eq!(t.wait(now + w - 1), Some(1));
            assert_eq!(t.wait(now + w), None);
            waits.push(w / 1000);
            now += w;
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(Tries::resume(u32::MAX, 5).wait(5), Some(60_000));
    }
}
