//! Testes adaptados de `src/camera.rs` do Zeus (MIT, Copyright (c) 2026 Carmine Paolino).

use super::*;

fn parts(f: &Frame) -> (&[u8], &[u8], &[u8]) {
    let (y, uv) = f.i420.split_at(f.width * f.height);
    let (u, v) = uv.split_at(uv.len() / 2);
    (y, u, v)
}

fn convert(pixel: Pixel, data: &[u8], width: usize, height: usize) -> Frame {
    let f = to_i420(pixel, data, width, height, width).unwrap();
    assert_eq!((f.width, f.height, f.i420.len()), (width & !1, height & !1, (width & !1) * (height & !1) * 3 / 2));
    f
}

#[test]
fn yu12_guarda_os_planos_e_pula_a_folga() {
    let data = [1, 2, 3, 4, 5, 6, 7, 8, 40, 50, 180, 200];
    assert_eq!(convert(Pixel::I420, &data, 4, 2).i420, data);
    let mut padded = Vec::new();
    for row in 0..4u8 {
        padded.extend([row; 4]);
        padded.extend([99; 4]);
    }
    for row in [[40, 41], [42, 43], [180, 181], [182, 183]] {
        padded.extend(row);
        padded.extend([99; 2]);
    }
    let f = to_i420(Pixel::I420, &padded, 4, 4, 8).unwrap();
    let (y, u, v) = parts(&f);
    assert_eq!(y, [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3]);
    assert_eq!((u, v), (&[40, 41, 42, 43][..], &[180, 181, 182, 183][..]));
}

#[test]
fn yu12_recusa_quadro_curto_e_medidas_invalidas() {
    for length in 0..12 {
        assert!(to_i420(Pixel::I420, &[0; 12][..length], 2, 2, 4).is_none());
    }
    for (width, height, stride) in [(0, 2, 2), (2, 0, 2), (3, 2, 4), (2, 3, 2), (4, 2, 2), (2, 2, 3), (2, 2, usize::MAX - 1)] {
        assert!(to_i420(Pixel::I420, &[0; 32], width, height, stride).is_none());
    }
}

#[test]
fn yuyv_mantem_a_luz_e_faz_a_media_da_cor() {
    // Y0 U Y1 V em cada linha.
    let data = [10, 100, 20, 200, 30, 110, 40, 210];
    assert_eq!(convert(Pixel::Yuyv, &data, 2, 2).i420, [10, 20, 30, 40, 105, 205]);
    // Ímpar: a coluna e a linha que sobram saem.
    let odd = [10, 100, 20, 200, 77, 77, 30, 110, 40, 210, 77, 77, 9, 9, 9, 9, 9, 9];
    assert_eq!(convert(Pixel::Yuyv, &odd, 3, 3).i420, [10, 20, 30, 40, 105, 205]);
}

#[test]
fn nv12_separa_a_cor_intercalada() {
    assert_eq!(convert(Pixel::Nv12, &[1, 2, 3, 4, 50, 60], 2, 2).i420, [1, 2, 3, 4, 50, 60]);
    // 3x3: a cor tem 2 pares por linha e 2 linhas.
    let odd = [1, 2, 9, 3, 4, 9, 9, 9, 9, 50, 60, 9, 9, 9, 9, 9, 9];
    assert_eq!(convert(Pixel::Nv12, &odd, 3, 3).i420, [1, 2, 3, 4, 50, 60]);
}

#[test]
fn rgb_e_bgr_dao_as_mesmas_cores() {
    // Vermelho em BT.601 de faixa limitada.
    for (width, height) in [(4, 2), (5, 3)] {
        for (pixel, red) in [(Pixel::Rgb, [255, 0, 0]), (Pixel::Bgr, [0, 0, 255])] {
            let f = convert(pixel, &red.repeat(width * height), width, height);
            let (y, u, v) = parts(&f);
            assert!(y.iter().all(|&y| y == 82) && u.iter().all(|&u| u == 90) && v.iter().all(|&v| v == 240), "{pixel:?} {:?}", f.i420);
        }
    }
    let white = convert(Pixel::Rgb, &[255; 12], 2, 2);
    assert_eq!(white.i420, [235, 235, 235, 235, 128, 128]);
    assert_eq!(convert(Pixel::Bgr, &[0; 12], 2, 2).i420, [16, 16, 16, 16, 128, 128]);
}

#[test]
fn mjpeg_e_decodificado() {
    for (width, height) in [(8, 4), (9, 5)] {
        let mut jpeg = Vec::new();
        image::RgbImage::from_pixel(width, height, image::Rgb([255, 0, 0])).write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg).unwrap();
        let f = convert(Pixel::Mjpeg, &jpeg, width as usize, height as usize);
        let (y, u, v) = parts(&f);
        // O JPEG perde um pouco.
        for (plane, want) in [(y, 82), (u, 90), (v, 240)] {
            assert!(plane.iter().all(|&p| p.abs_diff(want) <= 3), "{want}: {plane:?}");
        }
    }
    assert!(to_i420(Pixel::Mjpeg, b"lixo", 8, 4, 8).is_none());
}

#[test]
fn mjpeg_que_se_diz_bem_maior_que_o_negociado_e_recusado() {
    let mut jpeg = Vec::new();
    image::RgbImage::new(8, 4).write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg).unwrap();
    assert!(to_i420(Pixel::Mjpeg, &jpeg, 2, 2, 2).is_none());
    // Até o dobro da área passa, com o tamanho do próprio JPEG.
    let f = to_i420(Pixel::Mjpeg, &jpeg, 4, 4, 4).unwrap();
    assert_eq!((f.width, f.height), (8, 4));
}

/// Acrescenta `extra` bytes de lixo ao fim de cada linha de `row` bytes.
fn padded(data: &[u8], row: usize, extra: usize) -> Vec<u8> {
    data.chunks(row).flat_map(|line| line.iter().copied().chain(std::iter::repeat_n(99, extra))).collect()
}

#[test]
fn a_folga_por_linha_e_pulada_nos_formatos_crus() {
    // 4x4, um valor por byte. Bytes por linha: NV12 4 (6 linhas, contando a cor), YUYV 8, RGB e BGR 12.
    for (pixel, row, rows) in [(Pixel::Nv12, 4, 6), (Pixel::Yuyv, 8, 4), (Pixel::Rgb, 12, 4), (Pixel::Bgr, 12, 4)] {
        let tight: Vec<u8> = (0..row * rows).map(|n| (n * 5) as u8).collect();
        let want = convert(pixel, &tight, 4, 4).i420;
        let data = padded(&tight, row, 4);
        assert_eq!(to_i420(pixel, &data, 4, 4, row + 4).map(|f| f.i420), Some(want.clone()), "{pixel:?}");
        assert!(to_i420(pixel, &data[..data.len() - 5], 4, 4, row + 4).is_none(), "{pixel:?} curto");
        assert_eq!(to_i420(pixel, &tight, 4, 4, 0).map(|f| f.i420), Some(want), "{pixel:?} stride 0");
    }
}

#[test]
fn quadro_curto_e_recusado() {
    for pixel in [Pixel::Yuyv, Pixel::Nv12, Pixel::Rgb, Pixel::Bgr] {
        assert!(to_i420(pixel, &[0; 4], 2, 2, 2).is_none(), "{pixel:?}");
        assert!(to_i420(pixel, &[0; 64], 1, 2, 1).is_none(), "{pixel:?}");
    }
}

#[test]
fn pede_o_maior_modo_que_cabe_numa_taxa_usavel() {
    let mode = |width, height, pixel, fps| Mode { width, height, fps, pixel };
    let modes = [mode(1920, 1080, Pixel::Mjpeg, 30), mode(1280, 720, Pixel::Mjpeg, 30), mode(1280, 720, Pixel::Yuyv, 10), mode(640, 480, Pixel::Yuyv, 30)];
    assert_eq!(choose_mode(&modes, (1280, 720), 20), Some(modes[1]), "YUYV a 10 qps é lento demais");
    let tie = [mode(640, 480, Pixel::Mjpeg, 30), mode(640, 480, Pixel::Yuyv, 30)];
    assert_eq!(choose_mode(&tie, (1280, 720), 20), Some(tie[1]), "YUV cru ganha o empate");
    let big = [mode(3840, 2160, Pixel::Mjpeg, 30), mode(1920, 1080, Pixel::Mjpeg, 30)];
    assert_eq!(choose_mode(&big, (1280, 720), 20), Some(big[1]));
    let slow = [mode(1280, 720, Pixel::Yuyv, 10), mode(640, 480, Pixel::Yuyv, 30)];
    assert_eq!(choose_mode(&slow, (1280, 720), 20), Some(slow[1]), "o maior não vale a 10 qps");
    let upright = [mode(720, 1280, Pixel::Nv12, 30)];
    assert_eq!(choose_mode(&upright, (1280, 720), 20), Some(upright[0]));
    assert_eq!(choose_mode(&[], (1280, 720), 20), None);
}
