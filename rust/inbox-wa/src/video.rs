//! Vídeo numa chamada: o recebido, da biblioteca (H.264) ao decodificador, numa thread própria, e a negociação
//! com o outro lado (`VideoLink`, `next_act`).
//!
//! Limites da `whatsapp-rust` 0.8.0, corrigidos só na 0.9.0: uma imagem que repete o timestamp RTP da
//! anterior é descartada, e sem câmera ligada ela não manda relatório de recepção de vídeo, então o outro
//! lado pode cair para 600 kbit/s depois de uns 2 minutos.

use std::sync::Arc;
use std::time::Instant;

use inbox_core::call_audio::async_channel::{self, Sender};
use async_trait::async_trait;
use inbox_core::call_video::Frames;
use inbox_core::calls::OwnCamera;
use inbox_video::VideoDecoder;
use tokio::sync::watch;
use whatsapp_rust::CallError;
use whatsapp_rust::voip::{CallHandle, KeyframeUrgency, VideoFrame, VideoSink, VideoState, VideoUpgradeToken};

use crate::camera::Line;

/// Unidades à espera do decodificador. Cheia, a biblioteca descarta a nova e a perda é percebida adiante.
const QUEUE: usize = 16;

/// O que a chamada pede à biblioteca sobre vídeo. O `CallHandle` só existe com uma chamada real: os testes põem
/// outro no lugar.
#[async_trait]
pub trait VideoLink: Send + Sync {
    /// Estado (meu, do outro lado); `None` quando a chamada acabou.
    fn states(&self) -> Option<(VideoState, VideoState)>;
    fn ask_keyframe(&self);
    /// Pede vídeo numa chamada de voz.
    async fn start(&self, line: Line, sink: Sink) -> Result<(), CallError>;
    /// Aceita o pedido do outro lado.
    async fn accept(&self, request: VideoUpgradeToken, line: Line, sink: Sink) -> Result<(), CallError>;
    /// Volta a mandar numa chamada que já é de vídeo.
    async fn resume(&self, line: Line, sink: Sink) -> Result<(), CallError>;
    /// Para de mandar e avisa o outro lado; continua recebendo.
    async fn stop(&self) -> Result<(), CallError>;
}

#[async_trait]
impl VideoLink for CallHandle {
    fn states(&self) -> Option<(VideoState, VideoState)> {
        self.video_states()
    }
    fn ask_keyframe(&self) {
        self.request_peer_keyframe(KeyframeUrgency::Immediate);
    }
    async fn start(&self, line: Line, sink: Sink) -> Result<(), CallError> {
        self.start_video(line, sink).await
    }
    async fn accept(&self, request: VideoUpgradeToken, line: Line, sink: Sink) -> Result<(), CallError> {
        self.accept_video(request, line, sink).await
    }
    async fn resume(&self, line: Line, sink: Sink) -> Result<(), CallError> {
        self.resume_video(line, sink).await
    }
    async fn stop(&self) -> Result<(), CallError> {
        self.stop_video().await
    }
}

/// O que falta pedir à biblioteca para ela ficar de acordo com a câmera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Nothing,
    Start,
    Accept(VideoUpgradeToken),
    Resume,
    Stop,
}

/// `video`: a chamada já é de vídeo. `states`: (meu, do outro lado). `request`: pedido do outro lado sem resposta.
pub fn next_act(camera: OwnCamera, video: bool, (mine, peer): (VideoState, VideoState), request: Option<VideoUpgradeToken>) -> Act {
    let sending = mine == VideoState::Enabled || mine.is_upgrade_request();
    match (camera, request) {
        // Abrindo, ainda não se sabe se há o que anunciar.
        (OwnCamera::Starting, _) => Act::Nothing,
        (OwnCamera::Off | OwnCamera::Unavailable, _) => if sending { Act::Stop } else { Act::Nothing },
        (OwnCamera::On, _) if sending => Act::Nothing,
        (OwnCamera::On, Some(request)) => Act::Accept(request),
        (OwnCamera::On, None) if (video && mine == VideoState::Stopped) || !peer.is_inactive_for_call_mode() => Act::Resume,
        (OwnCamera::On, None) => Act::Start,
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

    #[test]
    fn o_que_pedir_a_biblioteca() {
        use OwnCamera::{Off, On, Starting, Unavailable};
        use VideoState::{Disabled, Enabled, Stopped, UpgradeRequestV2};
        let request = VideoUpgradeToken::builder().generation(1).epoch(1).build();
        for (camera, video, states, pending, act) in [
            (On, false, (Disabled, Disabled), None, Act::Start),
            (On, false, (UpgradeRequestV2, Disabled), None, Act::Nothing),
            (On, false, (Disabled, UpgradeRequestV2), Some(request), Act::Accept(request)),
            // Pedido cancelado antes: a chamada ainda é de voz, então pede de novo.
            (On, false, (Stopped, Disabled), None, Act::Start),
            (On, true, (Enabled, Enabled), None, Act::Nothing),
            (On, true, (Stopped, Enabled), None, Act::Resume),
            (On, true, (Stopped, Stopped), None, Act::Resume),
            (On, false, (Disabled, Enabled), None, Act::Resume),
            (Starting, true, (Enabled, Enabled), None, Act::Nothing),
            (Starting, true, (Stopped, Enabled), None, Act::Nothing),
            (Off, true, (Enabled, Enabled), None, Act::Stop),
            (Unavailable, true, (Enabled, Enabled), None, Act::Stop),
            (Off, false, (UpgradeRequestV2, Disabled), None, Act::Stop),
            (Off, true, (Stopped, Enabled), None, Act::Nothing),
            (Off, false, (Disabled, UpgradeRequestV2), Some(request), Act::Nothing),
        ] {
            assert_eq!(next_act(camera, video, states, pending), act, "{camera:?} {video} {states:?}");
        }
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
        assert!(library.is_closed());
        assert!(frames.changed().await.is_err(), "sem chamada, sem imagem");
        assert!(asks.recv().await.is_err(), "a thread terminou");
    }
}
