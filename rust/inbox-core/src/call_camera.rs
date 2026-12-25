//! Contrato da câmera do aparelho: quem captura (`inbox-camera`) entrega imagens a quem usa: a chamada
//! (`inbox-wa`) e a prévia de Configurações (`inbox-server`), uma de cada vez (`SharedCamera`).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

use crate::call_video::Frame;

pub const CAMERA_NONE: &str = "Nenhuma câmera encontrada.";
pub const CAMERA_FAILED: &str = if cfg!(windows) {
    "Não foi possível abrir a câmera. Veja se outro programa a usa e confira Configurações do Windows → Privacidade → Câmera."
} else {
    "Não foi possível abrir a câmera. Veja se outro programa a está usando."
};
pub const CAMERA_LOST: &str = "A câmera parou de responder.";
pub const CAMERA_BUSY: &str = "A câmera está em uso em outra parte do app.";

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

/// A câmera e a vez de usá-la, uma só no app inteiro (as contas dividem). A chamada passa na frente da prévia:
/// `claim` avisa quem mostra a prévia para soltar a vez.
pub struct SharedCamera {
    pub camera: Arc<dyn CallCamera>,
    turn: Arc<Semaphore>,
    calls: watch::Sender<usize>,
    /// A última lista lida, para responder enquanto a câmera está em uso.
    listed: watch::Sender<Vec<CameraDevice>>,
}

/// Uma chamada quer ou usa a câmera; soltar devolve a preferência.
pub struct Claim(Arc<SharedCamera>);

impl Drop for Claim {
    fn drop(&mut self) {
        self.0.calls.send_modify(|n| *n -= 1);
    }
}

impl SharedCamera {
    pub fn new(camera: Arc<dyn CallCamera>) -> Arc<Self> {
        Arc::new(Self { camera, turn: Arc::new(Semaphore::new(1)), calls: watch::channel(0).0, listed: watch::channel(Vec::new()).0 })
    }

    pub fn claim(self: &Arc<Self>) -> Claim {
        self.calls.send_modify(|n| *n += 1);
        Claim(self.clone())
    }

    pub fn claimed(&self) -> bool {
        *self.calls.borrow() > 0
    }

    /// Quantas chamadas querem a câmera; muda a cada `claim`.
    pub fn claims(&self) -> watch::Receiver<usize> {
        self.calls.subscribe()
    }

    /// Espera a vez até `limit`; solte a câmera antes da vez.
    pub async fn turn(&self, limit: Duration) -> Option<OwnedSemaphorePermit> {
        tokio::time::timeout(limit, self.turn.clone().acquire_owned()).await.ok()?.ok()
    }

    /// Como `turn`, numa thread de captura; `wanted` falso desiste.
    pub fn wait_turn(&self, limit: Duration, wanted: impl Fn() -> bool) -> Option<OwnedSemaphorePermit> {
        let deadline = Instant::now() + limit;
        while wanted() {
            if let Ok(turn) = self.turn.clone().try_acquire_owned() {
                return Some(turn);
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }

    /// Lê a lista de câmeras; só com a vez.
    pub fn list(&self) -> Vec<CameraDevice> {
        let devices = self.camera.devices();
        self.listed.send_replace(devices.clone());
        devices
    }

    pub fn listed(&self) -> watch::Receiver<Vec<CameraDevice>> {
        self.listed.subscribe()
    }

    /// Liga a câmera `id`; a que sumiu (ou `None`) dá lugar à primeira. O erro é o texto para a tela.
    pub fn open(&self, id: Option<&str>) -> Result<Box<dyn CameraStream>, &'static str> {
        let devices = self.list();
        let device = devices.iter().find(|d| Some(d.id.as_str()) == id).or(devices.first()).ok_or(CAMERA_NONE)?;
        self.camera.open(&device.id).map_err(|e| {
            eprintln!("[câmera] não abriu: {e:#}");
            CAMERA_FAILED
        })
    }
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
