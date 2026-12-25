//! Percebe quando uma imagem H.264 do outro lado perdeu a referência.
//!
//! Portado do Zeus (`src/call_video_loss.rs`), Copyright (c) 2026 Carmine Paolino, licença MIT:
//! texto completo em `THIRD-PARTY-NOTICES.md`, na raiz do repositório.
//!
//! O Zeus relata que, em chamada real, o openh264 decodifica sem erro uma imagem cuja referência não
//! chegou, e a tela mostra blocos borrados. Por isso os cabeçalhos das fatias são lidos aqui: o
//! `frame_num` das imagens de referência sobe de um em um (H.264 7.4.3), então um salto é referência
//! perdida, e uma imagem que não começa no macrobloco 0 perdeu a primeira fatia.
//!
//! Só o detector veio: o Zeus volta a mostrar a imagem danificada depois de 1 s parado; aqui ela fica
//! parada até o quadro-chave (`VideoDecoder`).

use openh264::nal_units;

/// O que os cabeçalhos dizem de uma imagem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit {
    /// Quadro-chave: dá para começar a decodificar aqui.
    pub idr: bool,
    /// Segue as anteriores sem buraco.
    pub intact: bool,
}

/// Acompanha o fluxo; recebe cada unidade uma vez, em ordem.
#[derive(Debug, Default)]
pub struct LossWatch {
    /// `log2_max_frame_num` do SPS. `None` enquanto não se sabe (ou o SPS traz matrizes de escala, que
    /// este leitor não percorre): aí nada é julgado.
    log2_max_frame_num: Option<u32>,
    /// `frame_num` da última imagem de referência.
    last_reference: Option<u32>,
}

impl LossWatch {
    pub fn read(&mut self, au: &[u8]) -> Unit {
        let mut idr = false;
        let mut intact = true;
        let mut first_slice = true;
        // Cada unidade vem com o `00 00 01` na frente.
        for unit in nal_units(au).filter_map(|unit| unit.get(3..)) {
            let Some(&header) = unit.first() else {
                continue;
            };
            match header & 0x1f {
                7 => {
                    self.log2_max_frame_num = sps_log2_max_frame_num(unit);
                    self.last_reference = None;
                }
                kind @ (1 | 5) if first_slice => {
                    first_slice = false;
                    idr = kind == 5;
                    let Some(log2) = self.log2_max_frame_num else {
                        continue;
                    };
                    let Some((first_mb, frame_num)) = slice_start(unit, log2) else {
                        continue;
                    };
                    if first_mb != 0 {
                        intact = false;
                    }
                    let reference = header & 0x60 != 0;
                    if kind == 1
                        && let Some(last) = self.last_reference
                    {
                        let next = (last + 1) & ((1 << log2) - 1);
                        if frame_num != last && frame_num != next {
                            intact = false;
                        }
                    }
                    // O IDR recomeça a conta; qualquer referência, mesmo depois de um buraco, é de onde a
                    // próxima conta.
                    if reference || kind == 5 {
                        self.last_reference = Some(frame_num);
                    }
                }
                _ => {}
            }
        }
        Unit { idr, intact }
    }
}

/// `log2_max_frame_num` de um SPS (H.264 7.3.2.1.1).
fn sps_log2_max_frame_num(sps: &[u8]) -> Option<u32> {
    let rbsp = unescape(sps.get(1..)?);
    let mut bits = Bits::new(&rbsp);
    let profile = bits.read(8)?;
    bits.read(16)?; // restrições e nível
    bits.ue()?; // seq_parameter_set_id
    if matches!(
        profile,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        if bits.ue()? == 3 {
            bits.read(1)?; // separate_colour_plane_flag
        }
        bits.ue()?; // bit_depth_luma_minus8
        bits.ue()?; // bit_depth_chroma_minus8
        bits.read(1)?; // qpprime_y_zero_transform_bypass_flag
        if bits.read(1)? == 1 {
            return None;
        }
    }
    let minus4 = bits.ue()?;
    (minus4 <= 12).then_some(minus4 + 4)
}

/// `first_mb_in_slice` e `frame_num` de uma fatia (H.264 7.3.3).
fn slice_start(slice: &[u8], log2_max_frame_num: u32) -> Option<(u32, u32)> {
    let rbsp = unescape(slice.get(1..)?);
    let mut bits = Bits::new(&rbsp);
    let first_mb = bits.ue()?;
    bits.ue()?; // slice_type
    bits.ue()?; // pic_parameter_set_id
    let frame_num = bits.read(log2_max_frame_num)?;
    Some((first_mb, frame_num))
}

/// Começo da unidade sem os bytes de prevenção de emulação; os cabeçalhos lidos cabem nele.
fn unescape(payload: &[u8]) -> Vec<u8> {
    const HEAD: usize = 64;
    let mut out = Vec::with_capacity(HEAD.min(payload.len()));
    let mut zeros = 0;
    for &byte in payload.iter().take(HEAD) {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

/// Lê bits do mais significativo para o menos.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.at / 8)?;
        let bit = (byte >> (7 - self.at % 8)) & 1;
        self.at += 1;
        Some(u32::from(bit))
    }

    fn read(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0, |value, _| Some((value << 1) | self.bit()?))
    }

    /// Número Exp-Golomb sem sinal.
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1 << zeros) - 1 + self.read(zeros)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Monta cabeçalhos bit a bit.
    #[derive(Default)]
    struct Writer {
        bytes: Vec<u8>,
        bits: usize,
    }

    impl Writer {
        fn put(&mut self, value: u32, count: u32) {
            for shift in (0..count).rev() {
                if self.bits % 8 == 0 {
                    self.bytes.push(0);
                }
                let bit = ((value >> shift) & 1) as u8;
                let last = self.bytes.len() - 1;
                self.bytes[last] |= bit << (7 - self.bits % 8);
                self.bits += 1;
            }
        }

        fn ue(&mut self, value: u32) {
            let coded = value + 1;
            let length = 32 - coded.leading_zeros();
            self.put(0, length - 1);
            self.put(coded, length);
        }

        /// Termina com o bit de parada: zeros no fim não viram número.
        fn finish(mut self) -> Vec<u8> {
            self.put(1, 1);
            self.bytes
        }
    }

    /// SPS perfil Main com `log2_max_frame_num` de 4 + `minus4`.
    fn sps(minus4: u32) -> Vec<u8> {
        let mut bits = Writer::default();
        bits.put(77, 8);
        bits.put(0x40, 8);
        bits.put(31, 8);
        bits.ue(0);
        bits.ue(minus4);
        let mut nal = vec![0x67];
        nal.extend(bits.finish());
        nal
    }

    fn slice(idr: bool, reference: bool, first_mb: u32, frame_num: u32, log2: u32) -> Vec<u8> {
        let mut bits = Writer::default();
        bits.ue(first_mb);
        bits.ue(if idr { 7 } else { 5 });
        bits.ue(0);
        bits.put(frame_num, log2);
        let header = match (idr, reference) {
            (true, _) => 0x65,
            (false, true) => 0x41,
            (false, false) => 0x01,
        };
        let mut nal = vec![header];
        nal.extend(bits.finish());
        nal
    }

    fn au(units: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        for unit in units {
            out.extend([0, 0, 0, 1]);
            out.extend(unit);
        }
        out
    }

    #[test]
    fn sps_da_a_largura_do_numero() {
        assert_eq!(sps_log2_max_frame_num(&sps(0)), Some(4));
        assert_eq!(sps_log2_max_frame_num(&sps(4)), Some(8));
    }

    #[test]
    fn sequencia_sem_buraco_esta_inteira() {
        let mut watch = LossWatch::default();
        assert!(watch.read(&au(&[sps(0), slice(true, true, 0, 0, 4)])).intact);
        for frame_num in 1..40 {
            assert!(watch.read(&au(&[slice(false, true, 0, frame_num % 16, 4)])).intact);
        }
    }

    #[test]
    fn referencia_perdida_e_percebida() {
        let mut watch = LossWatch::default();
        assert!(watch.read(&au(&[sps(0), slice(true, true, 0, 0, 4)])).intact);
        assert!(watch.read(&au(&[slice(false, true, 0, 1, 4)])).intact);
        assert!(!watch.read(&au(&[slice(false, true, 0, 3, 4)])).intact);
        // A conta segue da imagem que chegou.
        assert!(watch.read(&au(&[slice(false, true, 0, 4, 4)])).intact);
    }

    #[test]
    fn imagem_que_ninguem_usa_nao_e_perda() {
        let mut watch = LossWatch::default();
        assert!(watch.read(&au(&[sps(0), slice(true, true, 0, 0, 4)])).intact);
        // Quem não é referência não avança a conta: perder uma dessas deixa a próxima em ordem.
        assert!(watch.read(&au(&[slice(false, true, 0, 1, 4)])).intact);
        assert!(watch.read(&au(&[slice(false, false, 0, 2, 4)])).intact);
        assert!(watch.read(&au(&[slice(false, true, 0, 2, 4)])).intact);
    }

    #[test]
    fn falta_da_primeira_fatia_e_percebida() {
        let mut watch = LossWatch::default();
        assert!(watch.read(&au(&[sps(0), slice(true, true, 0, 0, 4)])).intact);
        assert!(!watch.read(&au(&[slice(false, true, 40, 1, 4)])).intact);
    }

    #[test]
    fn sem_sps_nada_e_julgado() {
        let mut watch = LossWatch::default();
        assert!(watch.read(&au(&[slice(false, true, 0, 5, 4)])).intact);
        assert!(watch.read(&au(&[slice(false, true, 0, 9, 4)])).intact);
    }

    #[test]
    fn bytes_de_emulacao_saem() {
        assert_eq!(
            unescape(&[1, 0, 0, 3, 1, 0, 0, 3, 0]),
            vec![1, 0, 0, 1, 0, 0, 0]
        );
    }
}
