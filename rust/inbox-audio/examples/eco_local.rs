//! Teste manual do áudio do aparelho: lista as saídas, toca o toque de
//! chamada por 3 s e devolve o microfone no alto-falante por ~5 s.
//!
//! Rodar (na máquina com som, de preferência com fone):
//! `cd rust && cargo run -p inbox-audio --example eco_local [id-da-saída]`

use std::time::{Duration, Instant};

use inbox_audio::DeviceAudio;
use inbox_core::call_audio::{CallAudio, Tone};

fn main() -> anyhow::Result<()> {
    let audio = DeviceAudio::new();

    println!("Saídas de áudio:");
    for d in audio.devices() {
        println!("  {}  ({})", d.name, d.id);
    }
    if let Some(id) = std::env::args().nth(1) {
        audio.set_device(Some(&id))?;
        println!("Usando a saída {id}");
    }

    println!("Toque de chamada recebida por 3 s...");
    audio.ring(Some(Tone::Incoming));
    std::thread::sleep(Duration::from_secs(3));
    audio.ring(None);
    std::thread::sleep(Duration::from_millis(300));

    println!("Eco local por 5 s: fale no microfone.");
    let ports = audio.open()?;
    let start = Instant::now();
    let mut frames = 0u32;
    while start.elapsed() < Duration::from_secs(5) {
        match ports.mic.recv_blocking() {
            Ok(frame) => {
                frames += 1;
                let _ = ports.speaker.try_send(frame);
            }
            Err(_) => break,
        }
    }
    drop(ports);
    println!("Fim: {frames} quadros de 60 ms (esperado ~83).");
    Ok(())
}
