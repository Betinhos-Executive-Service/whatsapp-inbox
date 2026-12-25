//! Contrato das imagens de uma chamada, a do outro lado e a da própria câmera: o `inbox-wa` publica a mais
//! nova, quem mostra (`inbox-server`) lê.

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

impl Frame {
    /// O I420 reduzido pela média para `w`×`h` (lados pares, nunca maiores que os da imagem).
    pub fn shrunk(&self, w: usize, h: usize) -> Vec<u8> {
        if (w, h) == (self.width, self.height) {
            return self.i420.clone();
        }
        let mut out = Vec::with_capacity(w * h * 3 / 2);
        let (y, uv) = self.i420.split_at(self.width * self.height);
        let (u, v) = uv.split_at(uv.len() / 2);
        shrink(y, (self.width, self.height), (w, h), &mut out);
        for plane in [u, v] {
            shrink(plane, (self.width / 2, self.height / 2), (w / 2, h / 2), &mut out);
        }
        out
    }
}

/// Reduz um plano pela média dos pixels que caem em cada ponto.
fn shrink(plane: &[u8], (sw, sh): (usize, usize), (dw, dh): (usize, usize), out: &mut Vec<u8>) {
    for y in 0..dh {
        let rows = y * sh / dh..(y + 1) * sh / dh;
        for x in 0..dw {
            let cols = x * sw / dw..(x + 1) * sw / dw;
            let sum: usize = rows.clone().flat_map(|r| &plane[r * sw..][cols.clone()]).map(|p| usize::from(*p)).sum();
            out.push((sum / (rows.len() * cols.len())) as u8);
        }
    }
}

/// Guarda só a última imagem: leitor lento perde as velhas em vez de acumular atraso. Fecha com a chamada.
pub type Frames = watch::Receiver<Option<Arc<Frame>>>;
