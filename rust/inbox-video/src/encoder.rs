//! H.264 da própria câmera, como o WhatsApp o lê.
//!
//! Portado do Zeus (`CameraEncoder` e `video_encoder`, `src/calls.rs`), Copyright (c) 2026 Carmine Paolino,
//! licença MIT: texto completo em `THIRD-PARTY-NOTICES.md`, na raiz do repositório. Tamanho e taxa vêm de quem
//! chama.

use std::ffi::c_int;

use inbox_core::call_video::Frame;
use openh264::OpenH264API;
use openh264::encoder::{BitRate, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod, Profile, RateControlMode};
use openh264::formats::YUVSource;

/// Metade da câmera comum de 30, e o passo de RTP que a biblioteca supõe.
pub const FPS: u32 = 15;
/// Quadro-chave sem ninguém pedir. É várias vezes maior que os outros: raro, só como rede de segurança.
const KEYFRAME_SECS: u32 = 5;
/// O WhatsApp separa as imagens pelo delimitador de unidade de acesso, que o openh264 não escreve.
const DELIMITER: [u8; 6] = [0, 0, 0, 1, 0x09, 0xf0];

pub struct VideoEncoder {
    /// Taxa pedida, em bit/s.
    bitrate: u32,
    /// Vale para um tamanho; imagem de outro tamanho pede outro, que começa por quadro-chave.
    h264: Option<H264>,
    /// Quadro-chave pedido e ainda não entregue: o codificador pode pular a imagem em que ele sairia.
    owed: bool,
}

struct H264 {
    size: (usize, usize),
    /// Taxa em que está agora.
    bitrate: u32,
    encoder: Encoder,
}

/// O que sai de uma imagem da câmera.
pub struct Encoded {
    /// Unidade de acesso Annex-B inteira; `None` quando o codificador pulou a imagem para caber na taxa.
    pub unit: Option<Vec<u8>>,
    pub keyframe: bool,
}

/// A imagem no tamanho enviado, com os lados maior e menor até `max_size`.
pub fn fit(frame: &Frame, max_size: (usize, usize)) -> Frame {
    let (width, height) = sent_size(frame.width, frame.height, max_size);
    Frame { width, height, i420: frame.shrunk(width, height), ..*frame }
}

impl VideoEncoder {
    pub fn new(bitrate: u32) -> Self {
        Self { bitrate, h264: None, owed: false }
    }

    /// Vale a partir da próxima imagem, sem quadro-chave.
    pub fn set_bitrate(&mut self, bitrate: u32) {
        self.bitrate = bitrate;
    }

    /// `frame`: já reduzida por `fit`.
    pub fn encode(&mut self, frame: &Frame, keyframe: bool) -> anyhow::Result<Encoded> {
        let (width, height) = (frame.width, frame.height);
        // Menor que um macrobloco não é imagem de câmera, e o openh264 não a aceita.
        anyhow::ensure!(width >= 16 && height >= 16, "imagem da câmera de {width}×{height}");
        // Se o openh264 recusar a taxa nova, um codificador novo a aplica, ao custo de um quadro-chave.
        if !self.h264.as_mut().is_some_and(|h264| h264.size == (width, height) && h264.set_bitrate(self.bitrate)) {
            self.h264 = Some(H264 { size: (width, height), bitrate: self.bitrate, encoder: h264(self.bitrate)? });
        }
        let h264 = &mut self.h264.as_mut().expect("criado acima").encoder;
        self.owed |= keyframe;
        if self.owed {
            h264.force_intra_frame();
        }
        let mut unit = DELIMITER.to_vec();
        let stream = h264.encode(&Planes(frame))?;
        let keyframe = stream.frame_type() == FrameType::IDR;
        stream.write_vec(&mut unit);
        self.owed &= !keyframe;
        Ok(Encoded { unit: (unit.len() > DELIMITER.len()).then_some(unit), keyframe })
    }
}

impl H264 {
    /// Muda a taxa com o codificador andando. A crate `openh264` não tem função para isso, só o `SetOption` cru.
    /// Precisa já ter codificado uma imagem; `false` se o openh264 recusou.
    fn set_bitrate(&mut self, bitrate: u32) -> bool {
        /// `ENCODER_OPTION_BITRATE` e `ENCODER_OPTION_MAX_BITRATE`, de `codec_app_def.h`.
        const TARGET: c_int = 5;
        const MAX: c_int = 6;
        /// `SBitrateInfo`, do mesmo arquivo. A camada 0 é a única que existe.
        #[repr(C)]
        struct BitrateInfo {
            layer: c_int,
            bitrate: c_int,
        }
        if bitrate == self.bitrate {
            return true;
        }
        // Os dois ficam iguais, como na criação; o alvo nunca pode passar do máximo no caminho.
        for option in if bitrate > self.bitrate { [MAX, TARGET] } else { [TARGET, MAX] } {
            let mut info = BitrateInfo { layer: 0, bitrate: bitrate.try_into().unwrap_or(c_int::MAX) };
            // SAFETY: as duas opções só leem um `SBitrateInfo` durante a chamada, e `info` vive além dela. A crate
            // só reaplica a taxa dela quando o tamanho muda, e tamanho novo ganha codificador novo.
            if unsafe { self.encoder.raw_api().set_option(option, (&raw mut info).cast()) } != 0 {
                return false;
            }
        }
        self.bitrate = bitrate;
        true
    }
}

/// Mantém a proporção; lados pares, sem aumentar.
fn sent_size(width: usize, height: usize, (long, short): (usize, usize)) -> (usize, usize) {
    let (side, other) = (width.max(height), width.min(height));
    // Dos dois limites, o que mais reduz.
    let (to, from) = if long * other <= short * side { (long, side) } else { (short, other) };
    let fit = |n: usize| if from > to { (n * to + from / 2) / from } else { n } & !1;
    (fit(width), fit(height))
}

/// Constrained Baseline, o que os aplicativos do WhatsApp decodificam. A taxa manda na qualidade: estourá-la
/// numa cena agitada é perda de pacote, então o codificador pode pular imagens (o Zeus não deixa; sem isso, uma
/// cena com muito ruído saiu a 2 Mbit/s no teste).
fn h264(bitrate: u32) -> anyhow::Result<Encoder> {
    let config = EncoderConfig::new()
        .profile(Profile::Baseline)
        .bitrate(BitRate::from_bps(bitrate))
        .rate_control_mode(RateControlMode::Bitrate)
        .max_frame_rate(FrameRate::from_hz(FPS as f32))
        .intra_frame_period(IntraFramePeriod::from_num_frames(FPS * KEYFRAME_SECS))
        .skip_frames(true);
    Ok(Encoder::with_api_config(OpenH264API::from_source(), config)?)
}

struct Planes<'a>(&'a Frame);

impl Planes<'_> {
    fn luma(&self) -> usize {
        self.0.width * self.0.height
    }
}

impl YUVSource for Planes<'_> {
    fn dimensions(&self) -> (usize, usize) {
        (self.0.width, self.0.height)
    }
    fn strides(&self) -> (usize, usize, usize) {
        (self.0.width, self.0.width / 2, self.0.width / 2)
    }
    fn y(&self) -> &[u8] {
        &self.0.i420[..self.luma()]
    }
    fn u(&self) -> &[u8] {
        &self.0.i420[self.luma()..self.luma() * 5 / 4]
    }
    fn v(&self) -> &[u8] {
        &self.0.i420[self.luma() * 5 / 4..]
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::VideoDecoder;

    const BITRATE: u32 = 500_000;

    fn fit(frame: &Frame) -> Frame {
        super::fit(frame, (640, 480))
    }

    fn picture(width: usize, height: usize, n: usize) -> Frame {
        let mut i420 = vec![128; width * height * 3 / 2];
        for (i, y) in i420[..width * height].iter_mut().enumerate() {
            *y = (40 + (i % width + n * 5) * 150 / width % 150) as u8;
        }
        Frame { width, height, rotation: 0, seq: 0, i420 }
    }

    fn is_key(unit: &[u8]) -> bool {
        unit.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 5)
    }

    #[test]
    fn sai_h264_que_o_decodificador_le_no_tamanho_certo() {
        for ((w, h), sent) in [((640, 480), (640, 480)), ((1280, 720), (640, 360)), ((1920, 1080), (640, 360)), ((320, 240), (320, 240)), ((480, 960), (320, 640)), ((641, 481), (640, 480))] {
            let (mut enc, mut dec) = (VideoEncoder::new(BITRATE), VideoDecoder::new().unwrap());
            for n in 0..20 {
                let sent_frame = fit(&picture(w, h, n));
                let out = enc.encode(&sent_frame, false).unwrap();
                let unit = out.unit.expect("cena calma não pula imagem");
                assert_eq!(unit[..6], DELIMITER);
                assert_eq!((is_key(&unit), out.keyframe), (n == 0, n == 0), "quadro {n}");
                assert_eq!((sent_frame.width, sent_frame.height, sent_frame.i420.len()), (sent.0, sent.1, sent.0 * sent.1 * 3 / 2));
                let seen = dec.push(&unit, 0, Instant::now()).frame.expect("imagem");
                assert_eq!((seen.width, seen.height), sent);
                let off = seen.i420.iter().zip(&sent_frame.i420).map(|(a, b)| usize::from(a.abs_diff(*b))).sum::<usize>() / seen.i420.len();
                assert!(off < 12, "imagem irreconhecível: diferença média {off}");
            }
        }
    }

    #[test]
    fn quadro_chave_quando_pedido_e_quando_o_tamanho_muda() {
        let mut enc = VideoEncoder::new(BITRATE);
        let sent: Vec<bool> = [(0, 640, 480, false), (1, 640, 480, false), (2, 640, 480, true), (3, 640, 480, false), (4, 1280, 720, false), (5, 1280, 720, false)]
            .map(|(n, w, h, key)| is_key(&enc.encode(&fit(&picture(w, h, n)), key).unwrap().unit.unwrap()))
            .into();
        assert_eq!(sent, [true, false, true, false, true, false]);
        assert!(enc.encode(&picture(2, 2, 0), false).is_err());
    }

    /// Cena agitada: a taxa não estoura, e um quadro-chave pedido sai mesmo que a imagem dele seja pulada.
    #[test]
    fn cena_agitada_cabe_na_taxa() {
        let (mut enc, mut dec) = (VideoEncoder::new(BITRATE), VideoDecoder::new().unwrap());
        let (mut bytes, mut skipped, mut owed, mut keys, mut noise) = (0, 0, false, 0, 1u32);
        for n in 0..150 {
            let mut f = picture(640, 480, n);
            for y in &mut f.i420[..640 * 200] {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *y = (noise >> 26) as u8 * 2 + 60;
            }
            let ask = n % 40 == 20;
            owed |= ask;
            let out = enc.encode(&f, ask).unwrap();
            let Some(unit) = out.unit else {
                skipped += 1;
                continue;
            };
            assert!(!owed || out.keyframe, "quadro {n}: pedido esquecido");
            owed = false;
            keys += usize::from(out.keyframe);
            bytes += unit.len();
            assert!(dec.push(&unit, 0, Instant::now()).frame.is_some(), "pular não quebra a referência");
        }
        assert!(skipped > 0 && keys >= 5, "{skipped} puladas, {keys} quadros-chave");
        let rate = bytes * 8 / 10;
        assert!(rate < BITRATE as usize * 3 / 2, "{rate} bit/s");
    }

    #[test]
    fn os_dois_lados_tem_limite() {
        for (camera, sent) in [((1280, 720), (960, 540)), ((1280, 960), (720, 540)), ((960, 1280), (540, 720)), ((640, 480), (640, 480)), ((1000, 1000), (540, 540))] {
            assert_eq!(sent_size(camera.0, camera.1, (960, 540)), sent, "{camera:?}");
        }
    }

    /// Cena que gasta o que lhe derem: textura que anda e um pouco de ruído.
    fn busy(n: usize, noise: &mut u32) -> Frame {
        let mut f = picture(640, 480, 0);
        for (i, y) in f.i420[..640 * 480].iter_mut().enumerate() {
            *noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let (x, row) = (i % 640 + n * 3, i / 640 + n);
            *y = (60 + (x / 8 * 37 + row / 8 * 91) % 110) as u8 + (*noise >> 28) as u8;
        }
        f
    }

    #[test]
    fn a_taxa_de_saida_acompanha_a_pedida() {
        let (mut enc, mut dec) = (VideoEncoder::new(444_000), VideoDecoder::new().unwrap());
        let (mut n, mut noise) = (0, 1);
        for target in [444_000, 200_000, 900_000, 311_000, 1_066_000] {
            enc.set_bitrate(target);
            let mut bytes = 0;
            // 2 s para assentar e 5 s de medida.
            for i in 0..FPS as usize * 7 {
                let out = enc.encode(&busy(n, &mut noise), false).unwrap();
                n += 1;
                let Some(unit) = out.unit else { continue };
                assert!(dec.push(&unit, 0, Instant::now()).frame.is_some());
                if i >= FPS as usize * 2 {
                    bytes += unit.len();
                }
            }
            let rate = bytes as f64 * 8.0 / 5.0;
            println!("pedida {target}, medida {rate:.0}");
            assert!((0.9..1.1).contains(&(rate / f64::from(target))), "pedida {target}, medida {rate:.0}");
        }
    }

    #[test]
    fn mudar_a_taxa_nao_custa_quadro_chave() {
        let mut enc = VideoEncoder::new(BITRATE);
        let keys: Vec<usize> = (0..60)
            .filter(|n| {
                enc.set_bitrate(BITRATE + (*n as u32 % 7) * 90_000 - (*n as u32 % 3) * 180_000);
                enc.encode(&picture(320, 240, *n), false).unwrap().keyframe
            })
            .collect();
        assert_eq!(keys, [0]);
    }

    #[test]
    fn quadro_chave_de_seguranca_a_cada_5_s() {
        let mut enc = VideoEncoder::new(BITRATE);
        let keys: Vec<usize> = (0..160).filter(|n| enc.encode(&picture(320, 240, *n), false).unwrap().keyframe).collect();
        assert_eq!(keys, [0, 75, 150]);
    }
}
