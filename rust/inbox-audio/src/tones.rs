//! Toques sintetizados, sem arquivo de som. Lógica pura: gera amostras mono
//! `f32` numa taxa qualquer.
//!
//! - Chamando (`Ringback`): 425 Hz, 1 s ligado e 4 s desligado (padrão
//!   brasileiro de sinal de chamada).
//! - Recebendo (`Incoming`): dois "sinos" (notas curtas com decaimento) a cada
//!   3 s.
//!
//! Toda nota começa e termina com rampa de 20 ms, para não estalar.

use std::f32::consts::TAU;

use inbox_core::call_audio::Tone;

const RINGBACK_HZ: f32 = 425.0;
const RINGBACK_ON: f32 = 1.0;
const RINGBACK_PERIOD: f32 = 5.0;
const RINGBACK_LEVEL: f32 = 0.18;

const INCOMING_PERIOD: f32 = 3.0;
/// Início (s) e frequência (Hz) de cada sino do ciclo.
const BELLS: [(f32, f32); 2] = [(0.0, 659.25), (0.45, 493.88)];
const BELL_LENGTH: f32 = 0.6;
const INCOMING_LEVEL: f32 = 0.28;

/// Rampa de entrada e saída de cada nota.
pub const EDGE: f32 = 0.02;

/// Gerador de um toque, amostra a amostra.
pub struct ToneGen {
    tone: Tone,
    rate: f32,
    n: u64,
}

impl ToneGen {
    pub fn new(tone: Tone, rate: u32) -> Self {
        Self {
            tone,
            rate: rate.max(1) as f32,
            n: 0,
        }
    }

    pub fn next_sample(&mut self) -> f32 {
        let t = self.n as f64 / f64::from(self.rate);
        self.n += 1;
        match self.tone {
            Tone::Ringback => ringback((t % f64::from(RINGBACK_PERIOD)) as f32, t),
            Tone::Incoming => incoming((t % f64::from(INCOMING_PERIOD)) as f32, t),
        }
    }
}

/// Envelope de uma nota de `length` segundos em `t`: rampa de `EDGE` nas pontas.
fn edges(t: f32, length: f32) -> f32 {
    if !(0.0..length).contains(&t) {
        return 0.0;
    }
    (t / EDGE).min((length - t) / EDGE).min(1.0)
}

fn ringback(in_cycle: f32, t: f64) -> f32 {
    let env = edges(in_cycle, RINGBACK_ON);
    if env == 0.0 {
        return 0.0;
    }
    RINGBACK_LEVEL * env * (TAU * RINGBACK_HZ * (t % 1.0) as f32).sin()
}

fn incoming(in_cycle: f32, _t: f64) -> f32 {
    let mut sum = 0.0;
    for (start, hz) in BELLS {
        let local = in_cycle - start;
        let env = edges(local, BELL_LENGTH);
        if env == 0.0 {
            continue;
        }
        // Sino: fundamental mais um parcial, decaindo.
        let decay = (-local * 5.0).exp();
        let wave = (TAU * hz * local).sin() + 0.35 * (TAU * hz * 2.0 * local).sin();
        sum += env * decay * wave / 1.35;
    }
    INCOMING_LEVEL * sum
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 16_000;

    /// Energia média por janela de 50 ms ao longo de `seconds`.
    fn windows(tone: Tone, seconds: usize) -> Vec<f32> {
        let mut g = ToneGen::new(tone, RATE);
        let win = RATE as usize / 20;
        (0..seconds * 20)
            .map(|_| (0..win).map(|_| g.next_sample().powi(2)).sum::<f32>() / win as f32)
            .collect()
    }

    #[test]
    fn chamando_toca_1s_e_cala_4s() {
        let w = windows(Tone::Ringback, 10);
        for (i, e) in w.iter().enumerate() {
            let t = (i as f32 * 0.05) % 5.0;
            // Janelas inteiras dentro do ligado (fora das rampas) têm som.
            if (0.05..0.95).contains(&t) {
                assert!(*e > 0.01, "janela {i} ({t} s) muda");
            }
            if t >= 1.0 {
                assert_eq!(*e, 0.0, "janela {i} ({t} s) com som");
            }
        }
    }

    #[test]
    fn chamando_e_425_hz() {
        let mut g = ToneGen::new(Tone::Ringback, RATE);
        let s: Vec<f32> = (0..RATE as usize).map(|_| g.next_sample()).collect();
        // Cruzamentos de zero de subida em 0,1..0,9 s ≈ 425 * 0,8.
        let mid = &s[1600..14_400];
        let ups = mid.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((338..=342).contains(&ups), "{ups} ciclos");
    }

    #[test]
    fn recebendo_dois_sinos_a_cada_3s() {
        let w = windows(Tone::Incoming, 9);
        // Por ciclo: som em 0–0,6 s e 0,45–1,05 s; silêncio de 1,05 s a 3 s.
        for (i, e) in w.iter().enumerate() {
            let t = (i as f32 * 0.05) % 3.0;
            if (0.05..0.15).contains(&t) || (0.5..0.6).contains(&t) {
                assert!(*e > 0.001, "janela {i} ({t} s) muda");
            }
            if t >= 1.1 {
                assert_eq!(*e, 0.0, "janela {i} ({t} s) com som");
            }
        }
        // Os ciclos se repetem iguais.
        for i in 0..60 {
            assert!(
                (w[i] - w[i + 60]).abs() < 1e-4,
                "janela {i} difere entre ciclos"
            );
        }
    }

    #[test]
    fn notas_comecam_e_terminam_sem_estalo() {
        for tone in [Tone::Ringback, Tone::Incoming] {
            let mut g = ToneGen::new(tone, RATE);
            let s: Vec<f32> = (0..RATE as usize * 6).map(|_| g.next_sample()).collect();
            let jump = s
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max);
            // O maior salto é o da própria onda (≤ 2π·f·A/taxa), nunca um degrau.
            assert!(jump < 0.15, "{tone:?}: salto {jump}");
            assert!(s[0].abs() < 1e-3);
        }
    }
}
