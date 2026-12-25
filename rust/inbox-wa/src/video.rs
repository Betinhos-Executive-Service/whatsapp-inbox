//! Vídeo recebido numa chamada: liga a biblioteca (H.264) ao decodificador, numa thread própria.
//!
//! Limites da `whatsapp-rust` 0.8.0, corrigidos só na 0.9.0: uma imagem que repete o timestamp RTP da
//! anterior é descartada, e sem câmera ligada ela não manda relatório de recepção de vídeo, então o outro
//! lado pode cair para 600 kbit/s depois de uns 2 minutos.

use std::sync::Arc;
use std::time::Instant;

use inbox_core::call_audio::async_channel::{self, Receiver, Sender};
use inbox_core::call_video::Frames;
use inbox_video::VideoDecoder;
use tokio::sync::watch;
use whatsapp_rust::voip::{VideoFrame, VideoSink, VideoSource};

/// Unidades à espera do decodificador. Cheia, a biblioteca descarta a nova e a perda é percebida adiante.
const QUEUE: usize = 16;

/// Atender só recebendo: uma fonte que nunca tem quadro.
pub struct NoCamera;

impl VideoSource for NoCamera {
    fn frames(&self) -> Receiver<Vec<u8>> {
        async_channel::bounded(1).1
    }
}

pub struct Sink(Sender<VideoFrame>);

impl VideoSink for Sink {
    fn playout(&self) -> Sender<VideoFrame> {
        self.0.clone()
    }
}

/// O vídeo que chega numa chamada. Soltar encerra a thread e fecha as imagens para quem as lê.
pub struct VideoIn {
    units: Sender<VideoFrame>,
    frames: Frames,
}

impl Drop for VideoIn {
    fn drop(&mut self) {
        self.units.close();
    }
}

impl VideoIn {
    /// `ask`: pede um quadro-chave ao outro lado.
    pub fn open(ask: impl Fn() + Send + 'static) -> anyhow::Result<Self> {
        let mut decoder = VideoDecoder::new()?;
        let (units, queue) = async_channel::bounded::<VideoFrame>(QUEUE);
        let (show, frames) = watch::channel(None);
        std::thread::Builder::new().name("video-recebido".into()).spawn(move || {
            while let Ok(unit) = queue.recv_blocking() {
                let out = decoder.push(&unit.data, unit.orientation, Instant::now());
                if out.ask_keyframe {
                    ask();
                }
                if let Some(frame) = out.frame {
                    show.send_replace(Some(Arc::new(frame)));
                }
            }
        })?;
        Ok(Self { units, frames })
    }

    pub fn sink(&self) -> Sink {
        Sink(self.units.clone())
    }

    pub fn frames(&self) -> Frames {
        self.frames.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openh264::encoder::Encoder;
    use openh264::formats::YUVBuffer;

    fn unit(data: Vec<u8>, orientation: u8) -> VideoFrame {
        VideoFrame::builder().data(data).keyframe(true).orientation(orientation).timestamp(0).generation(1).build()
    }

    #[tokio::test]
    async fn quadro_atravessa_a_thread_e_o_fim_fecha() {
        let (asked, asks) = async_channel::unbounded();
        let video = VideoIn::open(move || asked.try_send(()).unwrap()).unwrap();
        // O que a biblioteca segura até o fim da chamada.
        let library = video.sink().playout();
        let mut frames = video.frames();
        let picture = YUVBuffer::from_vec(vec![90; 320 * 240 * 3 / 2], 320, 240);
        library.send(unit(Encoder::new().unwrap().encode(&picture).unwrap().to_vec(), 1)).await.unwrap();
        frames.changed().await.unwrap();
        let f = frames.borrow_and_update().clone().unwrap();
        assert_eq!((f.width, f.height, f.rotation, f.seq), (320, 240, 3, 1));
        // Unidade estragada: pede quadro-chave e a última imagem boa fica.
        library.send(unit(vec![0, 0, 0, 1, 0x41, 0xff], 0)).await.unwrap();
        asks.recv().await.unwrap();
        assert!(!frames.has_changed().unwrap());

        drop(video);
        assert!(library.is_closed() && NoCamera.frames().is_closed());
        assert!(frames.changed().await.is_err(), "sem chamada, sem imagem");
        assert!(asks.recv().await.is_err(), "a thread terminou");
    }
}
