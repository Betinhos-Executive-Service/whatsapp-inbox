//! ENSAIO: codificar → empacotar (RTP + SRTP da 0.8.0) → desempacotar → decodificar, com quadro sintético.
use std::time::Instant;

use ensaio_video::{Quadro, codificador, dois_lados};
use openh264::decoder::Decoder;
use whatsapp_rust::wacore::voip::h264::{H264Depacketizer, au_has_idr, split_annexb};

fn p(mut v: Vec<f64>, q: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * q) as usize]
}

#[test]
fn ida_e_volta() {
    for (w, h, fps, bps) in [(640, 480, 30, 700_000), (960, 540, 25, 1_300_000), (1280, 720, 25, 1_800_000)] {
        let (mut enc, mut dec) = (codificador(fps as f32, bps), Decoder::new().unwrap());
        let (mut a, mut b) = dois_lados(fps);
        let (mut te, mut tr, mut td, mut db, mut bytes, mut pacotes) = (vec![], vec![], vec![], vec![], 0, 0);
        for n in 0..fps * 6 {
            let q = Quadro::sintetico(w, h, n);
            let t = Instant::now();
            let au = enc.encode(&q).unwrap().to_vec();
            te.push(t.elapsed().as_secs_f64() * 1e3);
            if n == 0 {
                let sps = split_annexb(&au).find(|nal| nal[0] & 31 == 7).expect("SPS").to_vec();
                println!("SPS {w}x{h}: perfil {} restricoes 0x{:02x} nivel {}", sps[1], sps[2], sps[3]);
                assert!(sps[1] == 66 && sps[2] & 0x40 != 0, "não é Constrained Baseline");
                assert!(au_has_idr(&au));
            }
            bytes += au.len();
            let t = Instant::now();
            let rtp = a.protect_video(&au);
            pacotes += rtp.len();
            let volta: Vec<Vec<u8>> = rtp.iter().filter_map(|x| b.unprotect_video(x)).flatten().collect();
            tr.push(t.elapsed().as_secs_f64() * 1e3);
            assert_eq!(volta.len(), 1, "quadro {n} não voltou inteiro");
            let t = Instant::now();
            let img = dec.decode(&volta[0]).unwrap().expect("imagem");
            let r = Quadro::de(&img);
            td.push(t.elapsed().as_secs_f64() * 1e3);
            db.push(q.psnr(&r));
        }
        println!(
            "{w}x{h}@{fps}: codificar p50 {:.1} p95 {:.1} ms | RTP+SRTP ida e volta p50 {:.2} ms | decodificar p50 {:.1} p95 {:.1} ms | {:.0} kbit/s | {pacotes} pacotes | PSNR min {:.1} dB",
            p(te.clone(), 0.5), p(te, 0.95), p(tr, 0.5), p(td.clone(), 0.5), p(td, 0.95), bytes as f64 * 8.0 / 6000.0, p(db.clone(), 0.0)
        );
        assert!(p(db, 0.0) > 28.0);
    }
}

/// Perder um quadro no meio e comparar com a mesma sequência sem perda, quadro a quadro. `passo` é o
/// movimento: grande demais, o codificador troca de cena sozinho (IDR) e esconde o efeito.
/// Com `inteiro_some` falso, só um pacote do meio do quadro se perde.
fn com_perda(passo: u32, inteiro_some: bool) {
    let (mut enc, mut dec, mut inteiro) = (codificador(15.0, 700_000), Decoder::new().unwrap(), Decoder::new().unwrap());
    let (mut a, mut b) = dois_lados(15);
    let (mut erros, mut sem_imagem, mut ruins, mut boas, mut pior, mut idrs) = (0, 0, 0, 0, f64::MAX, vec![]);
    for n in 0..45u32 {
        if n == 40 {
            enc.force_intra_frame();
        }
        let q = Quadro::sintetico(640, 480, n * passo);
        let au = enc.encode(&q).unwrap().to_vec();
        if au_has_idr(&au) {
            idrs.push(n);
        }
        let certo = q.psnr(&Quadro::de(&inteiro.decode(&au).unwrap().unwrap()));
        let rtp = a.protect_video(&au);
        let meio = rtp.len() / 2;
        let chegam = rtp.iter().enumerate().filter(|(i, _)| n != 10 || (!inteiro_some && *i != meio)).map(|(_, x)| x);
        for x in chegam.filter_map(|x| b.unprotect_video(x)).flatten() {
            let r = dec.decode(&x).map(|i| i.map(|i| q.psnr(&Quadro::de(&i))));
            if n < 10 {
                continue;
            }
            match r {
                Ok(Some(db)) if certo - db > 1.0 => {
                    ruins += 1;
                    pior = pior.min(db);
                }
                Ok(Some(_)) => boas += 1,
                Ok(None) => sem_imagem += 1,
                Err(_) => erros += 1,
            }
        }
    }
    println!("perda no quadro 10 ({}), movimento {passo}: IDRs em {idrs:?}; daí em diante {erros} erros, {sem_imagem} sem imagem, {ruins} estragadas sem erro ({}), {boas} iguais às sem perda", if inteiro_some { "inteiro" } else { "1 pacote" }, if ruins > 0 { format!("pior {pior:.1} dB") } else { "nenhuma".into() });
}

#[test]
fn quadro_perdido() {
    for (passo, inteiro_some) in [(9, true), (1, true), (1, false)] {
        com_perda(passo, inteiro_some);
    }
}

/// O que o rev do Zeus corrigiu (0b5e92fa) e a 0.8.0 não tem: duas imagens com o MESMO timestamp RTP
/// (visto em iPhone), sem deslocamento de tempo que as separe, e a segunda é jogada fora.
#[test]
fn a_080_descarta_imagem_que_repete_o_timestamp() {
    let mut d = H264Depacketizer::default();
    let primeira = d.push_with_time_offset(10, 9000, Some(12), &[0x41, 0x80, 1, 1], true);
    let segunda = d.push_with_time_offset(11, 9000, Some(12), &[0x41, 0x80, 2, 2], true);
    println!("mesmo timestamp: 1a entregue={} 2a entregue={}", primeira.is_some(), segunda.is_some());
    assert!(primeira.is_some());
    assert!(segunda.is_none(), "a 0.8.0 passou a entregar: atualizar o documento");
}
