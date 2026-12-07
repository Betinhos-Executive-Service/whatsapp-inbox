//! Porte de `server/poll.ts`: voto de enquete cifrado. A derivação do WhatsApp (HKDF-SHA256 sobre
//! pollId|criador|votante|"Poll Vote", AES-256-GCM com AAD `pollId\0votante`) é a mesma do wacore.

use whatsapp_rust::wacore::poll::{PollVoteCiphertext, compute_option_hash, decrypt_poll_vote_with_secret, encrypt_poll_vote_with_secret};

pub fn option_hash(name: &str) -> [u8; 32] {
    compute_option_hash(name)
}

/// Voto cifrado: payload (com a etiqueta no fim) e IV de 12 bytes.
pub fn encrypt_vote(options: &[String], secret: &[u8], poll_id: &str, creator: &str, voter: &str) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
    let hashes: Vec<Vec<u8>> = options.iter().map(|o| option_hash(o).to_vec()).collect();
    let (payload, iv) = encrypt_poll_vote_with_secret(&hashes, secret, poll_id, creator, voter).map_err(|e| anyhow::anyhow!("Não deu para cifrar o voto: {e}"))?;
    Ok((payload, iv.to_vec()))
}

#[derive(Debug, PartialEq)]
pub struct Decrypted {
    pub hashes: Vec<Vec<u8>>,
    pub creator: String,
    pub voter: String,
}

/// Tenta as formas possíveis de criador e votante (número ou LID), sem repetir; None = nenhuma serviu.
pub fn decrypt_vote(payload: &[u8], iv: &[u8], secret: &[u8], poll_id: &str, creators: &[String], voters: &[String]) -> Option<Decrypted> {
    if payload.len() < 16 {
        return None;
    }
    let ct = PollVoteCiphertext { enc_payload: payload, enc_iv: iv };
    for (ci, creator) in creators.iter().enumerate() {
        if creators[..ci].contains(creator) {
            continue;
        }
        for (vi, voter) in voters.iter().enumerate() {
            if voters[..vi].contains(voter) {
                continue;
            }
            if let Ok(hashes) = decrypt_poll_vote_with_secret(ct, secret, poll_id, creator, voter) {
                return Some(Decrypted { hashes, creator: creator.clone(), voter: voter.clone() });
            }
        }
    }
    None
}

/// Hashes escolhidos → nomes das opções, na ordem da enquete (hash desconhecido é ignorado).
pub fn options_from_hashes(options: &[String], hashes: &[Vec<u8>]) -> Vec<String> {
    options.iter().filter(|o| hashes.iter().any(|h| h.as_slice() == option_hash(o))).cloned().collect()
}
