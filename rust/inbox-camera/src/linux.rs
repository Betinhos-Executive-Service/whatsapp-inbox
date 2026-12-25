//! Video4Linux. Portado de `src/camera.rs` do Zeus (MIT, Copyright (c) 2026 Carmine Paolino).

use std::io;
use std::time::{Duration, Instant};

use anyhow::{Context, ensure};
use inbox_core::call_video::Frame;
use linuxvideo::format::{FrameIntervals, FrameSizes, PixFormat, PixelFormat};
use linuxvideo::{BufType, CapabilityFlags, Device, Fract};

use crate::convert::{Mode, Pixel, choose_mode};
use crate::{BUDGET, FPS};

/// Espera por um quadro: a pausa entre conferências, quanto até devolver a vez a quem lê e quanto até desistir.
const PAUSE: Duration = Duration::from_millis(5);
const PATIENCE: Duration = Duration::from_millis(200);
const STALLED: Duration = Duration::from_secs(5);

fn pixel(format: PixelFormat) -> Option<Pixel> {
    match &format.as_fourcc() {
        b"YU12" => Some(Pixel::I420),
        b"NV12" => Some(Pixel::Nv12),
        b"YUYV" => Some(Pixel::Yuyv),
        b"MJPG" | b"JPEG" => Some(Pixel::Mjpeg),
        b"RGB3" => Some(Pixel::Rgb),
        b"BGR3" => Some(Pixel::Bgr),
        _ => None,
    }
}

fn fourcc(pixel: Pixel) -> PixelFormat {
    PixelFormat::from_fourcc(*match pixel {
        Pixel::I420 => b"YU12",
        Pixel::Nv12 => b"NV12",
        Pixel::Yuyv => b"YUYV",
        Pixel::Mjpeg => b"MJPG",
        Pixel::Rgb => b"RGB3",
        Pixel::Bgr => b"BGR3",
    })
}

/// Quadros por segundo a partir do intervalo entre eles.
fn rate(interval: &Fract) -> u32 {
    interval.denominator().checked_div(interval.numerator()).unwrap_or(0)
}

/// Os nós que capturam vídeo, pelo nome da placa (o nó de metadados de uma câmera fica de fora).
pub fn list() -> Vec<(String, String)> {
    let Ok(devices) = linuxvideo::list() else { return Vec::new() };
    let mut found: Vec<(String, String)> = devices
        .flatten()
        .filter_map(|device| {
            let capabilities = device.capabilities().ok()?;
            if !capabilities.device_capabilities().contains(CapabilityFlags::VIDEO_CAPTURE) {
                return None;
            }
            Some((device.path().ok()?.to_string_lossy().into_owned(), capabilities.card().to_owned()))
        })
        .collect();
    found.sort();
    found
}

/// Os modos que o aparelho lista num formato que sabemos ler.
fn modes(device: &Device) -> Vec<Mode> {
    let mut modes = Vec::new();
    for description in device.formats(BufType::VIDEO_CAPTURE).flatten() {
        let format = description.pixel_format();
        let Some(pixel) = pixel(format) else { continue };
        let sizes: Vec<(u32, u32)> = match device.frame_sizes(format) {
            Ok(FrameSizes::Discrete(sizes)) => sizes.iter().map(|size| (size.width(), size.height())).collect(),
            // Câmera que aceita qualquer tamanho de uma faixa: pede o nosso, dentro dela.
            Ok(range) => vec![((BUDGET.0 as u32).clamp(range.min_width(), range.max_width()), (BUDGET.1 as u32).clamp(range.min_height(), range.max_height()))],
            Err(_) => continue,
        };
        for (width, height) in sizes {
            let fps = match device.frame_intervals(format, width, height) {
                Ok(FrameIntervals::Discrete(intervals)) => intervals.iter().map(|i| rate(i.fract())).max().unwrap_or(0),
                Ok(FrameIntervals::Stepwise(range) | FrameIntervals::Continuous(range)) => rate(range.min()),
                // Driver que não diz é levado na palavra depois.
                Err(_) => FPS,
            };
            modes.push(Mode { width, height, fps, pixel });
        }
    }
    modes
}

pub struct Camera {
    stream: linuxvideo::stream::ReadStream,
    pixel: Pixel,
    width: usize,
    height: usize,
    stride: usize,
    /// Quando veio o último quadro (ou quando abriu).
    last: Instant,
}

impl Camera {
    pub fn open(id: &str) -> anyhow::Result<Self> {
        let device = Device::open(id).context("a câmera não abriu")?;
        let chosen = choose_mode(&modes(&device), BUDGET, FPS).context("a câmera não oferece um formato que sabemos ler")?;
        let capture = device.video_capture(PixFormat::new(chosen.width, chosen.height, fourcc(chosen.pixel))).context("a câmera recusou o formato")?;
        // O driver pode ter ajustado o que foi pedido.
        let granted = capture.format();
        let pixel = pixel(granted.pixel_format()).context("a câmera escolheu um formato que não lemos")?;
        let (width, height, stride) = (granted.width() as usize, granted.height() as usize, granted.bytes_per_line() as usize);
        // Sem a taxa pedida, a câmera segue na dela.
        let _ = capture.set_frame_interval(Fract::new(1, FPS));
        let stream = capture.into_stream().context("a câmera não começou")?;
        Ok(Self { stream, pixel, width, height, stride, last: Instant::now() })
    }

    /// Espera um quadro e o entrega a `convert`. `None` também quando ainda não veio nenhum.
    pub fn read_with(&mut self, convert: fn(Pixel, &[u8], usize, usize, usize) -> Option<Frame>) -> anyhow::Result<Option<Frame>> {
        if !wait_frame(|| self.stream.will_block(), self.last)? {
            return Ok(None);
        }
        let frame = self.stream.dequeue(|view| Ok(if view.is_error() { None } else { convert(self.pixel, &view, self.width, self.height, self.stride) }))?;
        if frame.is_some() {
            self.last = Instant::now();
        }
        Ok(frame)
    }
}

/// Espera sem travar no `dequeue`, que não volta se a câmera parar sem erro. `false`: nada ainda, mas
/// quem lê precisa conferir se alguém ainda olha.
fn wait_frame(mut will_block: impl FnMut() -> io::Result<bool>, last: Instant) -> anyhow::Result<bool> {
    let since = Instant::now();
    loop {
        ensure!(last.elapsed() < STALLED, "a câmera parou de entregar imagens");
        if !will_block()? {
            return Ok(true);
        }
        if since.elapsed() >= PATIENCE {
            return Ok(false);
        }
        std::thread::sleep(PAUSE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_calada_devolve_a_vez_e_depois_de_5_s_e_erro() {
        let now = Instant::now();
        assert!(wait_frame(|| Ok(false), now).unwrap());
        assert!(!wait_frame(|| Ok(true), now).unwrap());
        assert!((PATIENCE..STALLED).contains(&now.elapsed()));
        assert!(wait_frame(|| Ok(true), now.checked_sub(STALLED).unwrap()).is_err());
    }
}
