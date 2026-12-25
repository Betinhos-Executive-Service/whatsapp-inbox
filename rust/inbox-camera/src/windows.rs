//! Media Foundation, pelo nokhwa. Portado de `src/camera.rs` do Zeus (MIT, Copyright (c) 2026 Carmine Paolino).

use anyhow::Context;
use inbox_core::call_video::Frame;
use nokhwa::utils::{ApiBackend, CameraFormat, CameraInfo, FrameFormat, RequestedFormat, RequestedFormatType, Resolution};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};

use crate::convert::{Mode, Pixel, choose_mode};
use crate::{BUDGET, FPS};

/// Os formatos que sabemos ler, com o nome que o nokhwa dá.
const READABLE: [(FrameFormat, Pixel); 5] = [
    (FrameFormat::NV12, Pixel::Nv12),
    (FrameFormat::YUYV, Pixel::Yuyv),
    (FrameFormat::MJPEG, Pixel::Mjpeg),
    (FrameFormat::RAWRGB, Pixel::Rgb),
    (FrameFormat::RAWBGR, Pixel::Bgr),
];
const FORMATS: [FrameFormat; 5] = [READABLE[0].0, READABLE[1].0, READABLE[2].0, READABLE[3].0, READABLE[4].0];

fn pixel(format: FrameFormat) -> Option<Pixel> {
    READABLE.iter().find(|(f, _)| *f == format).map(|(_, p)| *p)
}

/// O COM é por thread e o nokhwa só o inicia na primeira que o usa. Com as flags dele, a chamada que ele
/// fizer depois só ouve "já iniciado"; o resultado daqui não importa.
fn init_com() {
    // SAFETY: sem ponteiros; repetir na mesma thread é permitido.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
}

fn query() -> Vec<CameraInfo> {
    nokhwa::query(ApiBackend::Auto).unwrap_or_else(|e| {
        eprintln!("[câmera] não foi possível listar: {e}");
        Vec::new()
    })
}

/// O id é o link simbólico do aparelho: o índice muda quando se liga ou desliga uma câmera.
pub fn list() -> Vec<(String, String)> {
    init_com();
    query().into_iter().map(|info| (info.misc(), info.human_name())).collect()
}

pub struct Camera(nokhwa::Camera);

impl Camera {
    pub fn open(id: &str) -> anyhow::Result<Self> {
        init_com();
        let info = query().into_iter().find(|info| info.misc() == id).context("a câmera não está mais ligada")?;
        let any = RequestedFormat::with_formats(RequestedFormatType::None, &FORMATS);
        let mut camera = nokhwa::Camera::new(info.index().clone(), any).context("a câmera não abriu")?;
        let modes: Vec<Mode> = camera
            .compatible_camera_formats()
            .context("não foi possível ler os formatos da câmera")?
            .into_iter()
            .filter_map(|f| Some(Mode { width: f.resolution().width(), height: f.resolution().height(), fps: f.frame_rate(), pixel: pixel(f.format())? }))
            .collect();
        if let Some(chosen) = choose_mode(&modes, BUDGET, FPS) {
            if let Some((format, _)) = READABLE.iter().find(|(_, p)| *p == chosen.pixel) {
                let exact = CameraFormat::new(Resolution::new(chosen.width, chosen.height), *format, chosen.fps);
                let request = RequestedFormat::with_formats(RequestedFormatType::Exact(exact), std::slice::from_ref(format));
                if let Err(e) = camera.set_camera_requset(request) {
                    eprintln!("[câmera] ficou no formato dela: {e}");
                }
            }
        }
        camera.open_stream().context("a câmera não começou")?;
        Ok(Self(camera))
    }

    /// Espera um quadro e o entrega a `convert`. Soltar a câmera encerra o fluxo (o `Drop` do nokhwa).
    pub fn read_with(&mut self, convert: fn(Pixel, &[u8], usize, usize, usize) -> Option<Frame>) -> anyhow::Result<Option<Frame>> {
        let frame = self.0.frame()?;
        let (width, height) = (frame.resolution().width() as usize, frame.resolution().height() as usize);
        Ok(pixel(frame.source_frame_format()).and_then(|pixel| convert(pixel, frame.buffer(), width, height, width)))
    }
}
