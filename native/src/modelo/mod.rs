//! Estado da interface, sem tela nem banco: evento do domínio entra aqui e a tela desenha o que sair.
pub mod conversa;
pub mod hora;
pub mod lista;

use crate::dados::{Conversa, Falha};

/// O que chega do banco e do domínio para a tela.
pub enum Novidade {
    /// A lista inteira, lida de novo.
    Lista(Result<Vec<Conversa>, Falha>),
    /// Só uma conversa mudou; `None` quando ela saiu da lista (arquivada, trancada).
    Conversa { jid: String, conversa: Option<Conversa> },
}

/// O que a tela pede ao domínio.
pub enum Pedido {
    MarcaLida(String),
}
