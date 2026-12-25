//! Vídeo das chamadas: H.264 do outro lado → imagens prontas, e imagens da câmera → H.264 (`encoder`). Sem
//! rede nem thread própria: quem chama entrega tudo em ordem, fora das threads do tokio.

pub mod encoder;
mod loss;

use std::time::{Duration, Instant};

use inbox_core::call_video::Frame;
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;

use loss::LossWatch;

/// Espera entre pedidos de quadro-chave enquanto ele não chega.
const ASK_AGAIN: Duration = Duration::from_secs(1);

/// O que fazer depois de uma unidade.
#[derive(Debug, Default)]
pub struct Output {
    /// Imagem para mostrar; sem ela, vale a última.
    pub frame: Option<Frame>,
    /// Peça um quadro-chave ao outro lado.
    pub ask_keyframe: bool,
}

/// Decodifica o vídeo de uma chamada. Depois de uma perda não entrega nada até o próximo quadro-chave:
/// a tela fica na última imagem boa, sem blocos borrados.
pub struct VideoDecoder {
    h264: Decoder,
    loss: LossWatch,
    /// Último pedido de quadro-chave; `Some` enquanto a imagem está parada à espera dele.
    asked: Option<Instant>,
    seq: u32,
}

impl VideoDecoder {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self { h264: Decoder::new()?, loss: LossWatch::default(), asked: None, seq: 0 })
    }

    /// `au`: unidade de acesso Annex-B inteira; `orientation`: os bits de rotação que vieram com ela.
    pub fn push(&mut self, au: &[u8], orientation: u8, now: Instant) -> Output {
        let unit = self.loss.read(au);
        // Mesmo parado, tudo é decodificado: SPS e PPS podem vir numa unidade antes do quadro-chave.
        let decoded = self.h264.decode(au);
        let holding = self.asked.is_some();
        match decoded {
            // O openh264 aceita SPS cujo recorte zera um lado: isso não é imagem, e quem a reduzisse dividiria por zero.
            Ok(Some(image)) if unit.intact && (unit.idr || !holding) && !matches!(image.dimensions(), (0, _) | (_, 0)) => {
                self.asked = None;
                self.seq += 1;
                return Output { frame: Some(frame(&image, orientation, self.seq)), ask_keyframe: false };
            }
            Ok(None) if unit.intact && !holding => return Output::default(),
            _ => {}
        }
        let ask_keyframe = self.asked.is_none_or(|at| now.duration_since(at) >= ASK_AGAIN);
        if ask_keyframe {
            self.asked = Some(now);
        }
        Output { frame: None, ask_keyframe }
    }
}

fn frame(image: &impl YUVSource, orientation: u8, seq: u32) -> Frame {
    let (width, height) = image.dimensions();
    let (sy, su, sv) = image.strides();
    let mut i420 = Vec::with_capacity(width * height * 3 / 2);
    for (plane, stride, w, h) in [(image.y(), sy, width, height), (image.u(), su, width / 2, height / 2), (image.v(), sv, width / 2, height / 2)] {
        for row in plane.chunks(stride).take(h) {
            i420.extend_from_slice(&row[..w]);
        }
    }
    // O WhatsApp conta os quartos de volta no sentido anti-horário.
    Frame { width, height, rotation: (4 - (orientation & 3)) % 4, seq, i420 }
}

#[cfg(test)]
mod tests;
