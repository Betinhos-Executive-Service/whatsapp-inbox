use openh264::OpenH264API;
use openh264::encoder::{BitRate, Encoder, EncoderConfig, FrameRate, IntraFramePeriod, Profile, RateControlMode};
use openh264::formats::YUVBuffer;
use whatsapp_rust::wacore::voip::{VideoPipeline, VideoPipelineParams};

use super::*;

/// Lado de cada bloco do número gravado na imagem.
const CELL: usize = 32;

/// Fundo com movimento e, no canto, `n` em 16 blocos pretos ou brancos.
fn picture(w: usize, h: usize, n: u32) -> YUVBuffer {
    let mut data = vec![128u8; w * h * 3 / 2];
    for (i, y) in data[..w * h].iter_mut().enumerate() {
        let (row, col) = (i / w, i % w);
        *y = if row < 2 * CELL && col < 8 * CELL {
            if n >> (row / CELL * 8 + col / CELL) & 1 == 1 { 235 } else { 16 }
        } else {
            (40 + (col + n as usize * 3) * 150 / w % 150 + (row / 8 & 1) * 24) as u8
        };
    }
    YUVBuffer::from_vec(data, w, h)
}

fn number(f: &Frame) -> u32 {
    (0..16).filter(|bit| f.i420[(bit / 8 * CELL + CELL / 2) * f.width + bit % 8 * CELL + CELL / 2] > 125).map(|bit| 1 << bit).sum()
}

/// Constrained Baseline, como o do WhatsApp; quadro-chave só no começo ou quando pedido.
fn encoder() -> Encoder {
    let cfg = EncoderConfig::new()
        .profile(Profile::Baseline)
        .bitrate(BitRate::from_bps(1_500_000))
        .rate_control_mode(RateControlMode::Bitrate)
        .max_frame_rate(FrameRate::from_hz(15.0))
        .intra_frame_period(IntraFramePeriod::from_num_frames(3000))
        .scene_change_detect(false)
        .skip_frames(false);
    Encoder::with_api_config(OpenH264API::from_source(), cfg).unwrap()
}

/// O outro lado e este, com o RTP e o SRTP da biblioteca.
fn wire() -> (VideoPipeline, VideoPipeline) {
    let key: Vec<u8> = (0..32).collect();
    let side = |me: &str, peer: &str, ssrc| {
        VideoPipeline::new(&VideoPipelineParams { call_key: &key, self_lid: me, peer_lid: peer, ssrc, ts_stride: 6000, warp_mi_tag_len: 4 }).unwrap()
    };
    (side("111:1@lid", "222:2@lid", 1), side("222:2@lid", "111:1@lid", 2))
}

#[test]
fn ida_e_volta() {
    for (w, h) in [(640, 480), (1280, 720)] {
        let (mut enc, mut dec, (mut peer, mut me)) = (encoder(), VideoDecoder::new().unwrap(), wire());
        for n in 1..=30 {
            let au = enc.encode(&picture(w, h, n * 1021)).unwrap().to_vec();
            let units: Vec<_> = peer.protect_video(&au).iter().filter_map(|p| me.unprotect_video(p)).flatten().collect();
            assert_eq!(units.len(), 1);
            let out = dec.push(&units[0], 0, Instant::now());
            let f = out.frame.expect("imagem");
            assert!(!out.ask_keyframe);
            assert_eq!((f.width, f.height, f.i420.len(), f.seq, number(&f)), (w, h, w * h * 3 / 2, n, n * 1021));
        }
    }
}

/// O que acontece com o quadro 10.
#[derive(Clone, Copy, Debug)]
enum Loss {
    Whole,
    /// Um pacote do meio some no caminho.
    Packet,
    /// A unidade chega cortada ao decodificador.
    Truncated,
}

/// 15 quadros por segundo; o outro lado manda quadro-chave no 40.
fn with_loss(loss: Loss) {
    let (mut enc, mut dec, (mut peer, mut me)) = (encoder(), VideoDecoder::new().unwrap(), wire());
    // Movimento suficiente para o quadro não caber num pacote só.
    const STEP: u32 = 9;
    let start = Instant::now();
    let (mut shown, mut asked) = (vec![], vec![]);
    for n in 0..50u32 {
        if n == 40 {
            enc.force_intra_frame();
        }
        let au = enc.encode(&picture(640, 480, n * STEP)).unwrap().to_vec();
        let packets = peer.protect_video(&au);
        let middle = packets.len() / 2;
        assert!(packets.len() > 1 || n != 10);
        let arrive = packets.iter().enumerate().filter(|(i, _)| match loss {
            Loss::Whole => n != 10,
            Loss::Packet => n != 10 || *i != middle,
            Loss::Truncated => true,
        });
        for mut unit in arrive.filter_map(|(_, p)| me.unprotect_video(p)).flatten() {
            if n == 10 && matches!(loss, Loss::Truncated) {
                unit.truncate(unit.len() / 2);
            }
            let out = dec.push(&unit, 0, start + Duration::from_millis(u64::from(n) * 1000 / 15));
            shown.extend(out.frame.map(|f| number(&f) / STEP));
            if out.ask_keyframe {
                asked.push(n);
            }
        }
    }
    let good: Vec<u32> = (0..10).chain(40..50).collect();
    assert_eq!(shown, good, "{loss:?}: só as imagens boas");
    // Um pedido na hora e outro por segundo sem resposta.
    let first = if matches!(loss, Loss::Truncated) { 10 } else { 11 };
    assert_eq!(asked, [first, first + 15], "{loss:?}");
}

#[test]
fn perda_segura_a_ultima_boa_ate_o_quadro_chave() {
    for loss in [Loss::Whole, Loss::Packet, Loss::Truncated] {
        with_loss(loss);
    }
}

/// O caso que o Zeus viu em chamada real: o decodificador aceita a imagem, mas o número dela mostra que
/// falta uma referência.
#[test]
fn imagem_com_buraco_que_o_decodificador_aceita_nao_aparece() {
    let (mut enc, mut dec) = (encoder(), VideoDecoder::new().unwrap());
    let units: Vec<_> = (0..4).map(|n| enc.encode(&picture(640, 480, n)).unwrap().to_vec()).collect();
    let now = Instant::now();
    assert!(dec.push(&units[0], 0, now).frame.is_some());
    // O detector vê a 3 antes da 1; o decodificador não perdeu nada.
    dec.loss.read(&units[3]);
    let out = dec.push(&units[1], 0, now);
    assert!(out.frame.is_none() && out.ask_keyframe);
    assert!(dec.push(&units[2], 0, now).frame.is_none(), "espera o quadro-chave");
    enc.force_intra_frame();
    assert_eq!(number(&dec.push(&enc.encode(&picture(640, 480, 5)).unwrap().to_vec(), 0, now).frame.unwrap()), 5);
}

/// Entrar no meio do fluxo: nada decodifica até o quadro-chave, e ele é pedido uma vez só.
#[test]
fn comeco_perdido_pede_quadro_chave() {
    let (mut enc, mut dec) = (encoder(), VideoDecoder::new().unwrap());
    let now = Instant::now();
    enc.encode(&picture(640, 480, 0)).unwrap();
    let outs: Vec<Output> = (1..5).map(|n| dec.push(&enc.encode(&picture(640, 480, n)).unwrap().to_vec(), 0, now)).collect();
    assert!(outs.iter().all(|o| o.frame.is_none()));
    assert_eq!(outs.iter().filter(|o| o.ask_keyframe).count(), 1);
}

#[test]
fn troca_de_tamanho_e_rotacao_no_meio() {
    let mut dec = VideoDecoder::new().unwrap();
    let mut seen = vec![];
    for (w, h, orientation) in [(640, 480, 0), (320, 240, 1), (1280, 720, 2), (640, 480, 3)] {
        let mut enc = encoder();
        for n in 0..3 {
            let f = dec.push(&enc.encode(&picture(w, h, n)).unwrap().to_vec(), orientation, Instant::now()).frame.unwrap();
            assert_eq!((f.width, f.height, number(&f)), (w, h, n));
            seen.push(f.rotation);
        }
    }
    assert_eq!(seen, [0, 0, 0, 3, 3, 3, 2, 2, 2, 1, 1, 1]);
}

/// Bits de um SPS, só para montar o recorte hostil do teste abaixo.
struct Bits(Vec<bool>, usize);

impl Bits {
    fn bit(&mut self) -> bool {
        self.1 += 1;
        self.0[self.1 - 1]
    }

    fn ue(&mut self) -> u32 {
        let mut zeros = 0;
        while !self.bit() {
            zeros += 1;
        }
        (0..zeros).fold(1, |v, _| v << 1 | u32::from(self.bit())) - 1
    }

    fn put_ue(&mut self, v: u32) {
        let len = 32 - (v + 1).leading_zeros();
        self.0.extend(std::iter::repeat_n(false, len as usize - 1));
        self.0.extend((0..len).rev().map(|i| (v + 1) >> i & 1 == 1));
    }
}

/// O mesmo SPS com o recorte trocado: esquerda, direita, cima e baixo, em pares de pixels.
fn recrop(sps: &[u8], crop: [u32; 4]) -> Vec<u8> {
    // Sem os bytes de escape (00 00 03).
    let (mut raw, mut zeros) = (vec![], 0);
    for &b in &sps[1..] {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        raw.push(b);
    }
    // Depois do perfil e do nível: id, tamanho do frame_num, tipo de contagem (e o tamanho dela, no tipo 0),
    // referências, buracos, largura, altura e dois sinais. O recorte vem em seguida.
    let mut bits = Bits(raw.iter().flat_map(|b| (0..8).rev().map(move |i| b >> i & 1 == 1)).collect(), 24);
    bits.ue();
    bits.ue();
    if bits.ue() == 0 {
        bits.ue();
    }
    bits.ue();
    bits.bit();
    bits.ue();
    bits.ue();
    bits.bit();
    bits.bit();
    bits.0.truncate(bits.1);
    bits.0.push(true);
    crop.into_iter().for_each(|c| bits.put_ue(c));
    // Sem VUI, e o bit de parada.
    bits.0.extend([false, true]);
    let (mut out, mut zeros) = (vec![sps[0]], 0);
    for byte in bits.0.chunks(8) {
        let b = byte.iter().fold(0u8, |v, &bit| v << 1 | u8::from(bit)) << (8 - byte.len());
        if zeros >= 2 && b <= 3 {
            out.push(3);
            zeros = 0;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

/// Quem liga escolhe o SPS. Imagem de lado zero derrubaria o app na redução (divisão por zero, `panic = "abort"`).
#[test]
fn recorte_que_zera_um_lado_nao_vira_imagem() {
    for crop in [[0, 160, 0, 0], [0, 0, 0, 120]] {
        let au = encoder().encode(&picture(320, 240, 1)).unwrap().to_vec();
        let mut hostile = vec![];
        for nal in openh264::nal_units(&au) {
            let body = &nal[nal.iter().position(|&b| b == 1).unwrap() + 1..];
            hostile.extend([0, 0, 0, 1]);
            if body[0] & 31 == 7 { hostile.extend(recrop(body, crop)) } else { hostile.extend(body) }
        }
        let out = VideoDecoder::new().unwrap().push(&hostile, 0, Instant::now());
        assert!(out.frame.is_none() && out.ask_keyframe, "{crop:?}: {:?}", out.frame.map(|f| (f.width, f.height)));
    }
}
