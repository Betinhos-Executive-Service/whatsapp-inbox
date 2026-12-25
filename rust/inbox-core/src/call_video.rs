//! Contrato do vídeo recebido numa chamada: quem decodifica (`inbox-wa` com `inbox-video`) publica a
//! imagem mais nova, quem mostra (`inbox-server`) lê.

use std::sync::Arc;

use tokio::sync::watch;

/// Uma imagem pronta, em I420 sem folga nas linhas (plano Y, depois U e V com metade do tamanho).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    /// Quartos de volta no sentido horário que deixam a imagem em pé (0 a 3).
    pub rotation: u8,
    /// Número da imagem na chamada, a partir de 1.
    pub seq: u32,
    pub i420: Vec<u8>,
}

/// Guarda só a última imagem: leitor lento perde as velhas em vez de acumular atraso. Fecha com a chamada.
pub type Frames = watch::Receiver<Option<Arc<Frame>>>;
