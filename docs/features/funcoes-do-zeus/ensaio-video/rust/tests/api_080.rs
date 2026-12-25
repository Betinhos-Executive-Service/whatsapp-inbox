//! ENSAIO: só compila. Chama cada símbolo de vídeo 1:1 da `whatsapp-rust` 0.8.0 com os tipos certos.
#![allow(dead_code)]
use std::sync::Arc;

use whatsapp_rust::prelude::{Client, Jid};
use whatsapp_rust::types::call::{CallAction, IncomingCall};
use whatsapp_rust::voip::{
    AudioSink, AudioSource, CallEvent, CallHandle, KeyframeUrgency, TimedVideoFrame, VIDEO_UPGRADE_TIMEOUT, VideoFecConfig, VideoFrame, VideoSink, VideoSource, VideoState,
};

struct Camera(async_channel::Receiver<TimedVideoFrame>, async_channel::Receiver<Vec<u8>>);
impl VideoSource for Camera {
    fn frames(&self) -> async_channel::Receiver<Vec<u8>> {
        self.1.clone()
    }
    fn timed_frames(&self) -> Option<async_channel::Receiver<TimedVideoFrame>> {
        Some(self.0.clone())
    }
    fn rtp_timestamp_stride(&self) -> u32 {
        90_000 / 25
    }
}
struct Tela(async_channel::Sender<VideoFrame>);
impl VideoSink for Tela {
    fn playout(&self) -> async_channel::Sender<VideoFrame> {
        self.0.clone()
    }
}

/// Ligar já com vídeo.
async fn ligar<A: AudioSource, B: AudioSink>(c: &Arc<Client>, para: &Jid, mic: A, som: B, cam: Camera, tela: Tela) -> anyhow::Result<CallHandle> {
    Ok(c.voip().call(para).audio_opus(mic, som).video(cam, tela).start().await?)
}

/// Atender uma oferta de vídeo.
async fn atender<A: AudioSource, B: AudioSink>(c: &Arc<Client>, oferta: &IncomingCall, mic: A, som: B, cam: Camera, tela: Tela) -> anyhow::Result<CallHandle> {
    assert!(matches!(oferta.action, CallAction::Offer { is_video: true, .. }));
    Ok(c.voip().accept(oferta).audio_opus(mic, som).video(cam, tela).start().await?)
}

/// Durante a chamada: voz → vídeo, câmera desligada e religada, rotação, quadro-chave e FEC.
async fn durante(h: &CallHandle, ev: CallEvent, novas: impl Fn() -> (Camera, Tela)) -> anyhow::Result<()> {
    let (c, t) = novas();
    h.start_video(c, t).await?;
    h.stop_video().await?;
    let (c, t) = novas();
    h.resume_video(c, t).await?;
    h.re_request_video_upgrade().await?;
    h.announce_video_enabled().await?;
    h.set_video_orientation(1).await?;
    h.request_peer_keyframe(KeyframeUrgency::Immediate);
    h.set_video_fec(VideoFecConfig::default());
    let _: Option<(VideoState, VideoState)> = h.video_states();
    let _ = h.media_stats().video_fec_bytes_sent;
    match ev {
        CallEvent::PeerVideoStateChanged { state: _, orientation: _, upgrade_token: Some(token), .. } => {
            let (c, t) = novas();
            h.accept_video(token, c, t).await?;
        }
        // Controle de banda: a biblioteca só entrega os relatórios; decidir a taxa é do app.
        CallEvent::RtcpReceived { report_blocks: _, feedback: _, reports_video: _, .. } => {}
        CallEvent::OutboundMediaDropped { video_access_units: _, .. } | CallEvent::VideoKeyframeNeeded => {}
        _ => {}
    }
    Ok(())
}

#[test]
fn a_api_existe() {
    let q = TimedVideoFrame::builder().data(vec![0, 0, 0, 1, 9, 0xf0]).timestamp(0).captured_at(whatsapp_rust::wacore::time::Instant::now()).build();
    println!("API de vídeo da 0.8.0 compila; quadro de {} bytes; upgrade expira em {VIDEO_UPGRADE_TIMEOUT:?}", q.data.len());
}
