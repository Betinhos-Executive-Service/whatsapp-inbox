//! Servidor com câmera de mentira, para o roteiro `verificar-interface/camera.mjs`. Mesmas variáveis do
//! `inbox-server`, mais `INBOX_CAMERA_LIMIT` (segundos até a prévia fechar sozinha; padrão 120).

use std::sync::Arc;
use std::time::Duration;

use inbox_core::call_camera::FakeCamera;
use inbox_server::camera::{PREVIEW_IDLE, PREVIEW_LIMIT, Preview};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut config = inbox_server::Config::from_env()?;
    let fake = FakeCamera::new(&[("cam-a", "Webcam integrada"), ("cam-b", "Câmera USB HD"), ("ocupada", "Câmera em uso por outro programa")]);
    let limit = std::env::var("INBOX_CAMERA_LIMIT").ok().and_then(|s| s.parse().ok()).map_or(PREVIEW_LIMIT, Duration::from_secs);
    config.camera = Some(Preview::new(Arc::new(fake), limit, PREVIEW_IDLE));
    inbox_server::run(config).await
}
