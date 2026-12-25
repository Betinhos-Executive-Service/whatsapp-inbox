//! Contrato da câmera do aparelho: quem captura (`inbox-camera`) entrega imagens a quem mostra
//! (`inbox-server`, na prévia de Configurações).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::call_video::Frame;

/// Uma câmera que a interface pode escolher.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CameraDevice {
    pub id: String,
    pub name: String,
}

pub trait CallCamera: Send + Sync + 'static {
    /// Câmeras do aparelho, sem abrir nenhuma.
    fn devices(&self) -> Vec<CameraDevice>;
    /// Liga a câmera. Os objetos de captura do sistema não mudam de thread: abra, leia e solte na mesma.
    fn open(&self, id: &str) -> anyhow::Result<Box<dyn CameraStream>>;
}

/// Câmera ligada; soltar desliga.
pub trait CameraStream {
    /// Espera a próxima imagem (`seq` 0: quem lê é que numera). `None` quando não veio imagem inteira.
    fn read(&mut self) -> anyhow::Result<Option<Frame>>;
}

/// Câmera de mentira para os testes: conta quantas vezes foi ligada e solta, e cada imagem leva o seu
/// número em 16 blocos no canto de cima, para ser lido de volta. A de id `ocupada` não abre.
#[derive(Default)]
pub struct FakeCamera {
    pub devices: Vec<CameraDevice>,
    pub opened: Arc<AtomicUsize>,
    pub released: Arc<AtomicUsize>,
}

impl FakeCamera {
    pub fn new(devices: &[(&str, &str)]) -> Self {
        let devices = devices.iter().map(|(id, name)| CameraDevice { id: (*id).into(), name: (*name).into() }).collect();
        Self { devices, ..Self::default() }
    }
}

impl CallCamera for FakeCamera {
    fn devices(&self) -> Vec<CameraDevice> {
        self.devices.clone()
    }
    fn open(&self, id: &str) -> anyhow::Result<Box<dyn CameraStream>> {
        anyhow::ensure!(id != "ocupada", "câmera em uso");
        self.opened.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeStream { number: 0, released: self.released.clone() }))
    }
}

struct FakeStream {
    number: u32,
    released: Arc<AtomicUsize>,
}

impl CameraStream for FakeStream {
    fn read(&mut self) -> anyhow::Result<Option<Frame>> {
        std::thread::sleep(Duration::from_millis(33));
        self.number += 1;
        let (width, height) = (640usize, 480usize);
        let mut i420 = vec![128; width * height * 3 / 2];
        for y in 0..height {
            for x in 0..width {
                i420[y * width + x] = if x < 128 && y < 32 {
                    if (self.number >> ((y / 16) * 8 + x / 16)) & 1 == 1 { 235 } else { 16 }
                } else {
                    // Uma silhueta fora do centro: no espelho ela aparece do outro lado.
                    let (dx, head, body) = (x as i32 - 220, y as i32 - 190, y as i32 - 420);
                    if dx * dx + head * head < 80 * 80 || dx * dx / 4 + body * body < 110 * 110 { 160 } else { 60 + (y / 12) as u8 }
                };
            }
        }
        Ok(Some(Frame { width, height, rotation: 0, seq: 0, i420 }))
    }
}

impl Drop for FakeStream {
    fn drop(&mut self) {
        self.released.fetch_add(1, Ordering::SeqCst);
    }
}
