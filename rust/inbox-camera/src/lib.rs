//! Câmera do aparelho: Video4Linux no Linux, Media Foundation no Windows.
//!
//! Portado de `src/camera.rs` do Zeus (MIT, Copyright (c) 2026 Carmine Paolino; ver
//! `THIRD-PARTY-NOTICES.md`), sem o macOS e sem o que é da chamada.

use inbox_core::call_camera::{CallCamera, CameraDevice, CameraStream};
use inbox_core::call_video::Frame;

mod convert;
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod backend;

/// O maior tamanho e a taxa pedidos à câmera.
const BUDGET: (usize, usize) = (1280, 720);
const FPS: u32 = 30;

/// As câmeras deste aparelho.
pub struct DeviceCamera;

impl CallCamera for DeviceCamera {
    fn devices(&self) -> Vec<CameraDevice> {
        let mut seen = std::collections::HashSet::new();
        let mut devices = Vec::new();
        for (id, name) in backend::list() {
            let name = match name.trim() {
                "" => "Câmera".to_owned(),
                name => name.to_owned(),
            };
            // Mesmo nome duas vezes é uma câmera só, com um segundo nó.
            if seen.insert(name.clone()) {
                devices.push(CameraDevice { id, name });
            }
        }
        devices
    }

    fn open(&self, id: &str) -> anyhow::Result<Box<dyn CameraStream>> {
        Ok(Box::new(backend::Camera::open(id)?))
    }
}

impl CameraStream for backend::Camera {
    fn read(&mut self) -> anyhow::Result<Option<Frame>> {
        self.read_with(convert::to_i420)
    }
}
