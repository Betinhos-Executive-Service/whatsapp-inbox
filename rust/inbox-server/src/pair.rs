//! Conectar por número: o celular digita um código de 8 caracteres em vez de ler o QR.
//! Rota só deste servidor (fora de `tests/api-contract.json`); o número não vai para o log.

use inbox_core::wa::{PairCode, PairFailure, WA_DISABLED_ERROR, WA_STARTING_ERROR, WaClient};

use crate::actions::R;
use crate::http::HttpError;

const BAD_PHONE: &str = "Número inválido. Digite o código do país, o DDD e o número, como +55 11 90000-0000.";

/// Só os dígitos, com DDI: de 8 a 15 (E.164); no Brasil, 55 + DDD + 8 ou 9 dígitos.
/// Exige o `+`: sem ele, "11 90000-0000" viraria um número do código de país 1.
fn normalize(raw: &str) -> R<String> {
    let allowed = |c: char| c.is_ascii_digit() || c.is_whitespace() || "+-().".contains(c);
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    let size_ok = if digits.starts_with("55") {
        matches!(digits.len(), 12 | 13) && digits.as_bytes()[2] != b'0'
    } else {
        (8..=15).contains(&digits.len())
    };
    if raw.trim_start().starts_with('+') && raw.chars().all(allowed) && !digits.starts_with('0') && size_ok { Ok(digits) } else { Err(HttpError::new(400, BAD_PHONE)) }
}

/// `POST /api/pair-code`: confere o número antes de falar com o WhatsApp.
pub async fn request(wa: &dyn WaClient, disabled: bool, phone: &str) -> R<PairCode> {
    let digits = normalize(phone)?;
    if !wa.enabled() {
        return Err(HttpError::new(503, if disabled { WA_DISABLED_ERROR } else { WA_STARTING_ERROR }));
    }
    wa.pair_with_phone(&digits).await.map_err(|e| {
        let status = match e.downcast_ref::<PairFailure>() {
            Some(PairFailure::AlreadyConnected | PairFailure::Busy | PairFailure::Cancelled) => 409,
            Some(PairFailure::Refused | PairFailure::NotAllowed | PairFailure::NoAnswer) => 502,
            Some(PairFailure::NotReady) => 503,
            Some(PairFailure::Unsupported) => 501,
            None => 500,
        };
        HttpError::new(status, e.to_string())
    })
}

#[cfg(test)]
mod tests;
