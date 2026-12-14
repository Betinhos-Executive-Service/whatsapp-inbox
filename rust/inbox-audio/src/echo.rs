//! Cancelamento de eco e supressão de ruído do microfone, com o `sonora`
//! (port em Rust do processamento de áudio do WebRTC: AEC3, NS, filtro
//! passa-alta). Trabalha em blocos de 10 ms a 16 kHz.
//!
//! A referência (`render`) é o que de fato saiu no alto-falante, silêncio
//! incluído; o AEC3 acha sozinho o atraso entre ela e o eco no microfone.
//! Com fone de ouvido não há eco e o AEC3 entra em modo transparente.

use inbox_core::call_audio::SAMPLE_RATE;
use sonora::config::{EchoCanceller, EchoCanceller3Config, HighPassFilter, NoiseSuppression};
use sonora::{AudioProcessing, Config, StreamConfig};

/// Um bloco: 10 ms a 16 kHz, o único tamanho que o WebRTC processa.
pub const CHUNK: usize = SAMPLE_RATE as usize / 100;

pub struct Echo {
    apm: AudioProcessing,
    scratch: [f32; CHUNK],
}

/// AEC3 ajustado para caixas de som numa sala (medido no app Zeus): filtro
/// principal de 240 ms e modelo de reverberação que começa longo e segue a
/// sala. O padrão supõe eco curto de notebook/celular.
fn aec3_config() -> EchoCanceller3Config {
    let mut config = EchoCanceller3Config::default();
    config.ep_strength.default_len = -0.985;
    config.filter.refined.length_blocks = 60;
    config
}

impl Echo {
    /// `noise`: liga a supressão de ruído (os testes medem o AEC sozinho).
    pub fn new(noise: bool) -> Self {
        let stream = StreamConfig::new(SAMPLE_RATE, 1);
        let apm = AudioProcessing::builder()
            .config(Config {
                high_pass_filter: Some(HighPassFilter::default()),
                echo_canceller: Some(EchoCanceller::default()),
                noise_suppression: noise.then(NoiseSuppression::default),
                ..Config::default()
            })
            .echo_canceller3_config(aec3_config())
            .capture_config(stream)
            .render_config(stream)
            .build();
        Self {
            apm,
            scratch: [0.0; CHUNK],
        }
    }

    /// Um bloco do que tocou no alto-falante.
    pub fn render(&mut self, chunk: &[f32]) {
        if chunk.len() != CHUNK {
            return;
        }
        let _ = self
            .apm
            .process_render_f32(&[chunk], &mut [&mut self.scratch[..]]);
    }

    /// Processa um bloco do microfone no lugar.
    pub fn capture(&mut self, chunk: &mut [f32]) {
        if chunk.len() != CHUNK {
            return;
        }
        if self
            .apm
            .process_capture_f32(&[&chunk[..]], &mut [&mut self.scratch[..]])
            .is_ok()
        {
            chunk.copy_from_slice(&self.scratch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ruído pseudoaleatório parecido com voz (faixa larga, nível de fala).
    struct Noise(u64);
    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            ((self.0 >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 0.5
        }
    }

    fn energy(s: &[f32]) -> f64 {
        s.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / s.len() as f64
    }

    #[test]
    fn aec_reduz_eco_sintetico() {
        let seconds = 10;
        let total = SAMPLE_RATE as usize * seconds;
        let mut noise = Noise(0x9E37_79B9_7F4A_7C15);
        // Fala do outro lado (referência), modulada em sílabas de ~200 ms.
        let far: Vec<f32> = (0..total)
            .map(|i| {
                let syllable = ((i as f32 / 3200.0) * std::f32::consts::PI).sin().abs();
                noise.next() * syllable
            })
            .collect();
        // Eco: a referência atrasada 40 ms, atenuada, com um reflexo a 55 ms.
        let d1 = 640;
        let d2 = 880;
        let mic: Vec<f32> = (0..total)
            .map(|i| {
                let a = if i >= d1 { far[i - d1] * 0.5 } else { 0.0 };
                let b = if i >= d2 { far[i - d2] * 0.2 } else { 0.0 };
                a + b
            })
            .collect();

        let mut echo = Echo::new(false);
        let mut out = Vec::with_capacity(total);
        for (r, m) in far
            .as_chunks::<CHUNK>()
            .0
            .iter()
            .zip(mic.as_chunks::<CHUNK>().0)
        {
            echo.render(r);
            let mut c = [0.0f32; CHUNK];
            c.copy_from_slice(m);
            echo.capture(&mut c);
            out.extend_from_slice(&c);
        }
        // Mede depois da convergência (últimos 5 s).
        let tail = total / 2;
        let before = energy(&mic[tail..]);
        let after = energy(&out[tail..]);
        let db = 10.0 * (before / after.max(1e-12)).log10();
        eprintln!("eco: antes {before:.6}, depois {after:.8}, redução {db:.1} dB");
        assert!(db > 20.0, "redução de só {db:.1} dB");
    }

    #[test]
    fn fala_dupla_mantem_a_voz_local() {
        // O outro lado fala em sílabas (com pausas); a voz local (harmônicos
        // de 180 Hz, como voz sonora) entra na segunda metade. O eco sai e a
        // voz local fica, ao menos nas pausas de quem está do outro lado.
        let total = SAMPLE_RATE as usize * 10;
        let mut far_noise = Noise(7);
        let syllable = |i: usize| ((i as f32 / 3200.0) * std::f32::consts::PI).sin().max(0.0);
        let far: Vec<f32> = (0..total).map(|i| far_noise.next() * syllable(i)).collect();
        let near: Vec<f32> = (0..total)
            .map(|i| {
                if i < total / 2 {
                    return 0.0;
                }
                let t = i as f32 / SAMPLE_RATE as f32;
                (1..=8)
                    .map(|h| (std::f32::consts::TAU * 180.0 * h as f32 * t).sin() / h as f32)
                    .sum::<f32>()
                    * 0.05
            })
            .collect();
        let mic: Vec<f32> = (0..total)
            .map(|i| near[i] + if i >= 640 { far[i - 640] * 0.5 } else { 0.0 })
            .collect();
        let mut echo = Echo::new(false);
        let mut out = Vec::with_capacity(total);
        for (r, m) in far
            .as_chunks::<CHUNK>()
            .0
            .iter()
            .zip(mic.as_chunks::<CHUNK>().0)
        {
            echo.render(r);
            let mut c = [0.0f32; CHUNK];
            c.copy_from_slice(m);
            echo.capture(&mut c);
            out.extend_from_slice(&c);
        }
        let half = total / 2;
        let echo_db =
            10.0 * (energy(&mic[half / 2..half]) / energy(&out[half / 2..half]).max(1e-12)).log10();
        let all_db = 10.0 * (energy(&near[half..]) / energy(&out[half..]).max(1e-12)).log10();
        // Pausas do outro lado: segunda metade de cada ciclo de 400 ms, com o eco
        // (atrasado 40 ms) já calado.
        let pauses: Vec<usize> = (half..total)
            .filter(|i| (i - 640) % 6400 >= 3200 + 640 && (i - 640) % 6400 < 6400 - 160)
            .collect();
        let pick = |s: &[f32]| pauses.iter().map(|&i| s[i]).collect::<Vec<f32>>();
        let pause_db = 10.0 * (energy(&pick(&near)) / energy(&pick(&out)).max(1e-12)).log10();
        eprintln!(
            "fala dupla: eco -{echo_db:.1} dB; voz local -{all_db:.1} dB no todo, -{pause_db:.1} dB nas pausas"
        );
        assert!(echo_db > 20.0, "eco caiu só {echo_db:.1} dB");
        assert!(all_db < 6.0, "voz local caiu {all_db:.1} dB");
        assert!(pause_db < 6.0, "voz local caiu {pause_db:.1} dB nas pausas");
    }

    #[test]
    fn sem_eco_a_voz_local_passa() {
        // Sem nada no alto-falante, a voz do microfone não pode sumir.
        let total = SAMPLE_RATE as usize * 4;
        let mut noise = Noise(42);
        let mic: Vec<f32> = (0..total).map(|_| noise.next()).collect();
        let mut echo = Echo::new(false);
        let mut out = Vec::new();
        for m in mic.as_chunks::<CHUNK>().0 {
            echo.render(&[0.0; CHUNK]);
            let mut c = [0.0f32; CHUNK];
            c.copy_from_slice(m);
            echo.capture(&mut c);
            out.extend_from_slice(&c);
        }
        let tail = total / 2;
        let db = 10.0 * (energy(&mic[tail..]) / energy(&out[tail..]).max(1e-12)).log10();
        assert!(db < 3.0, "voz local caiu {db:.1} dB");
    }
}
