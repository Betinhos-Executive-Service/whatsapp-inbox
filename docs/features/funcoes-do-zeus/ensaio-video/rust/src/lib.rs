//! ENSAIO descartável do vídeo: quadro sintético, codificador e decodificador openh264 e o "fio" da
//! `whatsapp-rust` 0.8.0 (RTP H.264 + SRTP) entre dois lados, sem rede.
use openh264::OpenH264API;
use openh264::encoder::{BitRate, Encoder, EncoderConfig, FrameRate, IntraFramePeriod, Profile, RateControlMode};
use openh264::formats::YUVSource;
use whatsapp_rust::wacore::voip::{VideoPipeline, VideoPipelineParams};

pub const SELO: usize = 32;

/// Quadro I420 sem folga nas linhas.
pub struct Quadro {
    pub w: usize,
    pub h: usize,
    pub dados: Vec<u8>,
}

impl Quadro {
    /// Fundo em movimento com detalhe e, no canto, o número do quadro em 16 blocos preto/branco, para
    /// conferir na tela QUAL quadro foi desenhado.
    pub fn sintetico(w: usize, h: usize, n: u32) -> Self {
        let mut dados = vec![0u8; w * h * 3 / 2];
        let (y, uv) = dados.split_at_mut(w * h);
        let d = n as usize * 3;
        for l in 0..h {
            for c in 0..w {
                let textura = ((c / 8 + l / 8 + d / 8) & 1) * 24;
                y[l * w + c] = (40 + ((c + d) * 150 / w) % 150 + textura) as u8;
            }
        }
        for bit in 0..16 {
            let v = if n >> bit & 1 == 1 { 235 } else { 16 };
            let (cx, ly) = (bit % 8 * SELO, bit / 8 * SELO);
            for l in ly..ly + SELO {
                y[l * w + cx..l * w + cx + SELO].fill(v);
            }
        }
        let (cw, ch) = (w / 2, h / 2);
        for l in 0..ch {
            for c in 0..cw {
                uv[l * cw + c] = (90 + (c + d / 2) * 70 / cw % 70) as u8;
                uv[cw * ch + l * cw + c] = (100 + l * 60 / ch) as u8;
            }
        }
        // O selo é cinza puro: a leitura na tela não depende da conversão de cor.
        for p in 0..2 {
            for l in 0..SELO {
                uv[p * cw * ch + l * cw..][..4 * SELO].fill(128);
            }
        }
        Self { w, h, dados }
    }

    pub fn de(yuv: &impl YUVSource) -> Self {
        let (w, h) = yuv.dimensions();
        let (sy, su, sv) = yuv.strides();
        let mut dados = Vec::with_capacity(w * h * 3 / 2);
        for (plano, passo, pw, ph) in [(yuv.y(), sy, w, h), (yuv.u(), su, w / 2, h / 2), (yuv.v(), sv, w / 2, h / 2)] {
            for l in 0..ph {
                dados.extend_from_slice(&plano[l * passo..l * passo + pw]);
            }
        }
        Self { w, h, dados }
    }

    /// PSNR do brilho, em dB.
    pub fn psnr(&self, outro: &Self) -> f64 {
        assert_eq!((self.w, self.h), (outro.w, outro.h));
        let n = self.w * self.h;
        let soma: u64 = self.dados[..n].iter().zip(&outro.dados[..n]).map(|(a, b)| (i64::from(*a) - i64::from(*b)).pow(2) as u64).sum();
        10.0 * (255.0 * 255.0 / (soma as f64 / n as f64).max(1e-6)).log10()
    }
}

impl YUVSource for Quadro {
    fn dimensions(&self) -> (usize, usize) {
        (self.w, self.h)
    }
    fn strides(&self) -> (usize, usize, usize) {
        (self.w, self.w / 2, self.w / 2)
    }
    fn y(&self) -> &[u8] {
        &self.dados[..self.w * self.h]
    }
    fn u(&self) -> &[u8] {
        &self.dados[self.w * self.h..][..self.w * self.h / 4]
    }
    fn v(&self) -> &[u8] {
        &self.dados[self.w * self.h * 5 / 4..]
    }
}

/// Constrained Baseline com taxa fixa, como o Zeus (`src/calls.rs:1242`).
pub fn codificador(fps: f32, bps: u32) -> Encoder {
    let cfg = EncoderConfig::new()
        .profile(Profile::Baseline)
        .bitrate(BitRate::from_bps(bps))
        .rate_control_mode(RateControlMode::Bitrate)
        .max_frame_rate(FrameRate::from_hz(fps))
        .intra_frame_period(IntraFramePeriod::from_num_frames((fps * 5.0) as u32))
        .skip_frames(false);
    Encoder::with_api_config(OpenH264API::from_source(), cfg).expect("codificador")
}

/// Os dois lados de uma chamada com as chaves reais do SRTP da biblioteca, sem rede.
pub fn dois_lados(fps: u32) -> (VideoPipeline, VideoPipeline) {
    let chave: Vec<u8> = (0..32).collect();
    let lado = |eu: &str, outro: &str, ssrc| {
        VideoPipeline::new(&VideoPipelineParams { call_key: &chave, self_lid: eu, peer_lid: outro, ssrc, ts_stride: 90_000 / fps, warp_mi_tag_len: 4 }).expect("pipeline")
    };
    (lado("111:1@lid", "222:2@lid", 0x1111), lado("222:2@lid", "111:1@lid", 0x2222))
}
