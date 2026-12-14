//! Conversão entre o formato do aparelho (qualquer taxa, qualquer número de
//! canais, `f32`) e o da chamada (16 kHz mono, quadros de 960 amostras `i16`).
//! Lógica pura, sem placa de som, para os testes.

use std::collections::VecDeque;

use inbox_core::call_audio::SAMPLE_RATE;

/// Converte uma amostra `i16` para `f32` em [-1, 1).
pub fn to_f32(sample: i16) -> f32 {
    f32::from(sample) / 32_768.0
}

/// Converte uma amostra `f32` para `i16`, saturando.
pub fn to_i16(sample: f32) -> i16 {
    (sample * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16
}

/// Reamostragem linear de um fluxo, amostra a amostra, guardando a posição
/// entre chamadas para que a fronteira dos blocos não desloque nada.
///
/// Com taxas iguais devolve as mesmas amostras (com uma de atraso); de 48 kHz
/// para 16 kHz devolve exatamente uma a cada três.
#[derive(Debug, Clone)]
pub struct Linear {
    /// Amostras de entrada por amostra de saída.
    step: f64,
    /// Onde cai a próxima amostra de saída, em amostras de entrada depois de `last`.
    at: f64,
    last: f32,
}

impl Linear {
    pub fn new(from: u32, to: u32) -> Self {
        Self {
            step: f64::from(from.max(1)) / f64::from(to.max(1)),
            at: 1.0,
            last: 0.0,
        }
    }

    pub fn push(&mut self, sample: f32, mut out: impl FnMut(f32)) {
        while self.at < 1.0 {
            out(self.last + (sample - self.last) * self.at as f32);
            self.at += self.step;
        }
        self.at -= 1.0;
        self.last = sample;
    }
}

/// Microfone: amostras intercaladas do aparelho → 16 kHz mono, entregues em
/// blocos de tamanho fixo.
pub struct MicConverter {
    channels: usize,
    resampler: Linear,
    pending: VecDeque<f32>,
}

impl MicConverter {
    pub fn new(rate: u32, channels: u16) -> Self {
        Self {
            channels: usize::from(channels.max(1)),
            resampler: Linear::new(rate, SAMPLE_RATE),
            pending: VecDeque::new(),
        }
    }

    /// Recebe um bloco do aparelho (intercalado; canais somados em média).
    pub fn push(&mut self, interleaved: &[f32]) {
        let channels = self.channels;
        let pending = &mut self.pending;
        for frame in interleaved.chunks_exact(channels) {
            let mono = frame.iter().sum::<f32>() / channels as f32;
            self.resampler.push(mono, |s| pending.push_back(s));
        }
    }

    /// Tira o próximo bloco de `size` amostras a 16 kHz, se já houver.
    pub fn pop(&mut self, size: usize) -> Option<Vec<f32>> {
        (self.pending.len() >= size).then(|| self.pending.drain(..size).collect())
    }

    /// Descarta o que sobrar além de `keep` amostras (atraso acumulado).
    pub fn trim(&mut self, keep: usize) {
        let extra = self.pending.len().saturating_sub(keep);
        self.pending.drain(..extra);
    }
}

/// Alto-falante: quadros de 16 kHz mono → amostras intercaladas do aparelho.
pub struct SpeakerConverter {
    channels: usize,
    resampler: Linear,
    /// Amostras mono já na taxa do aparelho, à espera do callback.
    pending: VecDeque<f32>,
}

impl SpeakerConverter {
    pub fn new(rate: u32, channels: u16) -> Self {
        Self {
            channels: usize::from(channels.max(1)),
            resampler: Linear::new(SAMPLE_RATE, rate),
            pending: VecDeque::new(),
        }
    }

    /// Preenche `out` (intercalado). Puxa quadros de `next` só quando falta
    /// amostra; sem quadro, completa com silêncio. `played` recebe cada amostra
    /// mono que de fato vai para o aparelho (o silêncio também), para servir
    /// de referência ao cancelamento de eco.
    pub fn fill(
        &mut self,
        out: &mut [f32],
        mut next: impl FnMut() -> Option<Vec<i16>>,
        mut played: impl FnMut(f32),
    ) {
        let frames = out.len() / self.channels;
        while self.pending.len() < frames {
            let Some(frame) = next() else { break };
            let pending = &mut self.pending;
            for sample in frame {
                self.resampler
                    .push(to_f32(sample), |s| pending.push_back(s));
            }
        }
        for frame in out.chunks_exact_mut(self.channels) {
            let sample = self.pending.pop_front().unwrap_or(0.0);
            frame.fill(sample);
            played(sample);
        }
    }
}

/// Junta amostras em quadros de tamanho fixo.
pub struct Framer {
    size: usize,
    buf: Vec<i16>,
}

impl Framer {
    pub fn new(size: usize) -> Self {
        Self {
            size,
            buf: Vec::with_capacity(size),
        }
    }

    pub fn push(&mut self, samples: &[f32], mut emit: impl FnMut(Vec<i16>)) {
        for &s in samples {
            self.buf.push(to_i16(s));
            if self.buf.len() == self.size {
                emit(std::mem::replace(
                    &mut self.buf,
                    Vec::with_capacity(self.size),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inbox_core::call_audio::FRAME_SAMPLES;

    /// Alimenta o conversor do microfone com uma rampa (cada amostra vale o seu
    /// índice, igual em todos os canais) em blocos de tamanhos variados e
    /// devolve os quadros de 960.
    fn mic_frames(rate: u32, channels: u16, input_samples: usize) -> Vec<Vec<f32>> {
        let mut conv = MicConverter::new(rate, channels);
        let ch = usize::from(channels);
        let ramp: Vec<f32> = (0..input_samples)
            .flat_map(|i| std::iter::repeat_n(i as f32, ch))
            .collect();
        let mut frames = Vec::new();
        // Tamanhos irregulares, como os callbacks do aparelho.
        let sizes = [441, 480, 1024, 7, 960, 333];
        let mut at = 0;
        let mut k = 0;
        while at < ramp.len() {
            let n = (sizes[k % sizes.len()] * ch).min(ramp.len() - at);
            conv.push(&ramp[at..at + n]);
            while let Some(f) = conv.pop(FRAME_SAMPLES) {
                frames.push(f);
            }
            at += n;
            k += 1;
        }
        frames
    }

    fn check_mic(rate: u32, channels: u16) {
        let seconds = 2;
        let frames = mic_frames(rate, channels, rate as usize * seconds);
        let step = f64::from(rate) / f64::from(SAMPLE_RATE);
        // 2 s a 16 kHz = 32 000 amostras = 33 quadros e um resto.
        assert_eq!(frames.len(), 16_000 * seconds / FRAME_SAMPLES);
        let all: Vec<f32> = frames.iter().flatten().copied().collect();
        for f in &frames {
            assert_eq!(f.len(), FRAME_SAMPLES);
        }
        // A rampa sai na posição exata: amostra k = entrada em k * passo
        // (a primeira saída é a primeira entrada). Nada perdido nem repetido.
        for (k, s) in all.iter().enumerate() {
            let want = k as f64 * step;
            assert!(
                (f64::from(*s) - want).abs() < 0.02,
                "{rate} Hz/{channels} canais: amostra {k} = {s}, esperado {want}"
            );
        }
    }

    #[test]
    fn microfone_48k_estereo_vira_quadros_de_960() {
        check_mic(48_000, 2);
    }

    #[test]
    fn microfone_44k1_mono_vira_quadros_de_960() {
        check_mic(44_100, 1);
    }

    #[test]
    fn microfone_16k_mono_passa_intacto() {
        let frames = mic_frames(16_000, 1, 16_000 * 2);
        let all: Vec<f32> = frames.iter().flatten().copied().collect();
        assert_eq!(frames.len(), 33);
        for (k, s) in all.iter().enumerate() {
            assert_eq!(*s, k as f32);
        }
    }

    #[test]
    fn microfone_soma_canais_em_media() {
        let mut conv = MicConverter::new(16_000, 2);
        let input: Vec<f32> = (0..2000).flat_map(|_| [0.5, -0.1]).collect();
        conv.push(&input);
        let frame = conv.pop(FRAME_SAMPLES).expect("quadro");
        assert!(frame[1..].iter().all(|s| (s - 0.2).abs() < 1e-6));
    }

    /// Toca `n` quadros de rampa (amostra k vale k) num aparelho e devolve o
    /// que saiu, intercalado, até o silêncio.
    fn speaker_output(rate: u32, channels: u16, n: usize, callback: usize) -> Vec<f32> {
        let mut conv = SpeakerConverter::new(rate, channels);
        let mut frames = (0..n).map(|q| {
            (0..FRAME_SAMPLES)
                .map(|i| (q * FRAME_SAMPLES + i) as i16)
                .collect::<Vec<i16>>()
        });
        let ch = usize::from(channels);
        let expected = n * FRAME_SAMPLES * rate as usize / 16_000;
        let mut out = Vec::new();
        while out.len() < (expected + 4 * callback) * ch {
            let mut buf = vec![0.0; callback * ch];
            conv.fill(&mut buf, || frames.next(), |_| {});
            out.extend(buf);
        }
        out
    }

    fn check_speaker(rate: u32, channels: u16, callback: usize) {
        let n = 5;
        let out = speaker_output(rate, channels, n, callback);
        let ch = usize::from(channels);
        let mono: Vec<f32> = out.chunks_exact(ch).map(|f| f[0]).collect();
        for f in out.chunks_exact(ch) {
            assert!(f.iter().all(|s| *s == f[0]), "canais diferentes");
        }
        let step = f64::from(SAMPLE_RATE) / f64::from(rate);
        let last = (n * FRAME_SAMPLES - 1) as f64;
        // Saída k = entrada em k * passo, até o fim dos quadros; depois silêncio.
        let mut played = 0;
        for (k, s) in mono.iter().enumerate() {
            let want = k as f64 * step;
            if want <= last - 1.0 {
                let got = f64::from(*s) * 32_768.0;
                assert!(
                    (got - want).abs() < 0.05,
                    "{rate} Hz: saída {k} = {got}, esperado {want}"
                );
                played += 1;
            }
        }
        // Todas as amostras dos quadros saíram: 5 quadros a 16 kHz viram
        // 5 * 960 * rate/16k no aparelho (com até um passo de folga no fim).
        let expected = (n * FRAME_SAMPLES) as f64 / step;
        assert!(
            (played as f64 - expected).abs() <= 2.0 / step + 1.0,
            "{played} vs {expected}"
        );
        assert!(
            mono[mono.len() - callback..].iter().all(|s| *s == 0.0),
            "sem silêncio no fim"
        );
    }

    #[test]
    fn alto_falante_48k_estereo() {
        check_speaker(48_000, 2, 441);
    }

    #[test]
    fn alto_falante_44k1_mono() {
        check_speaker(44_100, 1, 512);
    }

    #[test]
    fn alto_falante_16k_mono_passa_intacto() {
        let out = speaker_output(16_000, 1, 3, 100);
        // A última amostra só sai quando chega a seguinte (atraso de uma).
        for (k, s) in out.iter().take(3 * FRAME_SAMPLES - 1).enumerate() {
            assert_eq!(to_i16(*s), k as i16);
        }
    }

    #[test]
    fn framer_emite_quadros_exatos() {
        let mut framer = Framer::new(FRAME_SAMPLES);
        let mut got = Vec::new();
        for _ in 0..100 {
            framer.push(&[0.0; 160], |f| got.push(f));
        }
        assert_eq!(got.len(), 100 * 160 / FRAME_SAMPLES);
        assert!(got.iter().all(|f| f.len() == FRAME_SAMPLES));
    }
}
