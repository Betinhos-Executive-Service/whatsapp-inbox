//! Escolha do modo e conversão dos formatos da câmera para I420 (YUV 4:2:0 sem folga, lados pares).
//!
//! Portado de `src/camera.rs` do Zeus (MIT, Copyright (c) 2026 Carmine Paolino).

use inbox_core::call_video::Frame;

/// Formato de pixel que este módulo lê.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixel {
    /// Só o V4L2 entrega (o nokhwa não tem este formato).
    #[cfg_attr(windows, allow(dead_code))]
    I420,
    Nv12,
    Yuyv,
    Mjpeg,
    Rgb,
    Bgr,
}

/// Um jeito de a câmera entregar: tamanho, taxa e formato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub pixel: Pixel,
}

/// O maior tamanho que cabe em `budget` (em pé ou deitado) a uma taxa usável; no mesmo tamanho, YUV cru
/// antes de MJPEG, que custa decodificar. Câmera só com imagens maiores dá a menor delas.
pub fn choose_mode(modes: &[Mode], budget: (usize, usize), fps: u32) -> Option<Mode> {
    let (long, short) = (budget.0.max(budget.1), budget.0.min(budget.1));
    let fits = |mode: &Mode| {
        let (width, height) = (mode.width as usize, mode.height as usize);
        width.max(height) <= long && width.min(height) <= short
    };
    let preference = |pixel: Pixel| match pixel {
        Pixel::I420 | Pixel::Nv12 => 3,
        Pixel::Yuyv => 2,
        Pixel::Mjpeg => 1,
        Pixel::Rgb | Pixel::Bgr => 0,
    };
    let usable: Vec<&Mode> = modes.iter().filter(|m| m.fps >= fps.min(15) && m.width >= 2 && m.height >= 2).collect();
    let fitting: Vec<&Mode> = usable.iter().copied().filter(|m| fits(m)).collect();
    let pool = if fitting.is_empty() { usable } else { fitting };
    pool.into_iter()
        .max_by_key(|mode| {
            let pixels = u64::from(mode.width) * u64::from(mode.height);
            (if fits(mode) { pixels } else { u64::MAX - pixels }, mode.fps.min(fps), preference(mode.pixel))
        })
        .copied()
}

/// Converte um quadro da câmera, cortando a última linha ou coluna ímpar. `stride` são os bytes por linha
/// do primeiro plano: menor que uma linha cheia quer dizer sem folga (o I420 o recusa). `None` quando os
/// dados não têm um quadro inteiro ou o JPEG se diz bem maior que o negociado.
pub fn to_i420(pixel: Pixel, data: &[u8], width: usize, height: usize, stride: usize) -> Option<Frame> {
    if pixel == Pixel::Mjpeg {
        // O cabeçalho é que manda quanto alocar: um JPEG de 1 KB pode se dizer com 13000×13000.
        let size = image::ImageReader::with_format(std::io::Cursor::new(data), image::ImageFormat::Jpeg).into_dimensions().ok()?;
        if size.0 as usize * size.1 as usize > width * height * 2 {
            return None;
        }
        let picture = image::load_from_memory_with_format(data, image::ImageFormat::Jpeg).ok()?.to_rgb8();
        return rgb(picture.as_raw(), picture.width() as usize, picture.height() as usize, 0, false);
    }
    match pixel {
        Pixel::I420 => planar(data, width, height, stride),
        Pixel::Nv12 => nv12(data, width, height, stride),
        Pixel::Yuyv => yuyv(data, width, height, stride),
        Pixel::Rgb => rgb(data, width, height, stride, false),
        Pixel::Bgr => rgb(data, width, height, stride, true),
        Pixel::Mjpeg => None,
    }
}

fn frame(width: usize, height: usize, y: Vec<u8>, u: Vec<u8>, v: Vec<u8>) -> Frame {
    let mut i420 = y;
    i420.extend(u);
    i420.extend(v);
    Frame { width, height, rotation: 0, seq: 0, i420 }
}

/// YU12 do V4L2: Y, U e V num buffer só; as linhas de cor têm metade da folga das de luz.
fn planar(data: &[u8], width: usize, height: usize, stride: usize) -> Option<Frame> {
    if width < 2 || height < 2 || !width.is_multiple_of(2) || !height.is_multiple_of(2) || stride < width || !stride.is_multiple_of(2) {
        return None;
    }
    let y_len = stride.checked_mul(height)?;
    let chroma_stride = stride / 2;
    let chroma_len = chroma_stride.checked_mul(height / 2)?;
    let data = data.get(..y_len.checked_add(chroma_len.checked_mul(2)?)?)?;
    let plane = |offset: usize, row_stride: usize, columns: usize, rows: usize| {
        let mut out = Vec::with_capacity(columns * rows);
        for row in 0..rows {
            out.extend_from_slice(&data[offset + row * row_stride..][..columns]);
        }
        out
    };
    Some(frame(
        width,
        height,
        plane(0, stride, width, height),
        plane(y_len, chroma_stride, width / 2, height / 2),
        plane(y_len + chroma_len, chroma_stride, width / 2, height / 2),
    ))
}

fn yuyv(data: &[u8], width: usize, height: usize, stride: usize) -> Option<Frame> {
    let (even_w, even_h) = (width & !1, height & !1);
    let stride = stride.max(width * 2);
    if even_w == 0 || even_h == 0 || data.len() < stride.checked_mul(height)? {
        return None;
    }
    let mut y = Vec::with_capacity(even_w * even_h * 3 / 2);
    let mut u = Vec::with_capacity(even_w * even_h / 4);
    let mut v = Vec::with_capacity(even_w * even_h / 4);
    for row in 0..even_h {
        let line = &data[row * stride..][..even_w * 2];
        y.extend(line.iter().step_by(2));
        if row % 2 == 0 {
            let next = &data[(row + 1) * stride..][..even_w * 2];
            for (pair, below) in line.as_chunks::<4>().0.iter().zip(next.as_chunks::<4>().0) {
                u.push(((u16::from(pair[1]) + u16::from(below[1])) / 2) as u8);
                v.push(((u16::from(pair[3]) + u16::from(below[3])) / 2) as u8);
            }
        }
    }
    Some(frame(even_w, even_h, y, u, v))
}

/// O plano de cor vem logo depois do de luz, com a mesma folga.
fn nv12(data: &[u8], width: usize, height: usize, stride: usize) -> Option<Frame> {
    let (even_w, even_h) = (width & !1, height & !1);
    let stride = stride.max(width);
    let chroma_stride = stride.max(width.div_ceil(2) * 2);
    let y_len = stride.checked_mul(height)?;
    if even_w == 0 || even_h == 0 || data.len() < y_len.checked_add(chroma_stride.checked_mul(height.div_ceil(2))?)? {
        return None;
    }
    let mut y = Vec::with_capacity(even_w * even_h * 3 / 2);
    for row in 0..even_h {
        y.extend_from_slice(&data[row * stride..][..even_w]);
    }
    let chroma = &data[y_len..];
    let mut u = Vec::with_capacity(even_w * even_h / 4);
    let mut v = Vec::with_capacity(even_w * even_h / 4);
    for row in 0..even_h / 2 {
        for pair in chroma[row * chroma_stride..][..even_w].as_chunks::<2>().0 {
            u.push(pair[0]);
            v.push(pair[1]);
        }
    }
    Some(frame(even_w, even_h, y, u, v))
}

/// BT.601 de faixa limitada, o mesmo que a página desfaz ao desenhar.
fn rgb(data: &[u8], width: usize, height: usize, stride: usize, bgr: bool) -> Option<Frame> {
    let (even_w, even_h) = (width & !1, height & !1);
    let stride = stride.max(width * 3);
    if even_w == 0 || even_h == 0 || data.len() < stride.checked_mul(height)? {
        return None;
    }
    let pixel = |x: usize, y: usize| {
        let at = y * stride + x * 3;
        let (r, g, b) = (i32::from(data[at]), i32::from(data[at + 1]), i32::from(data[at + 2]));
        if bgr { (b, g, r) } else { (r, g, b) }
    };
    let mut y = Vec::with_capacity(even_w * even_h * 3 / 2);
    for row in 0..even_h {
        for column in 0..even_w {
            let (r, g, b) = pixel(column, row);
            y.push((((66 * r + 129 * g + 25 * b + 128) >> 8) + 16).clamp(0, 255) as u8);
        }
    }
    let mut u = Vec::with_capacity(even_w * even_h / 4);
    let mut v = Vec::with_capacity(even_w * even_h / 4);
    for row in (0..even_h).step_by(2) {
        for column in (0..even_w).step_by(2) {
            let mut sum = (0, 0, 0);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (r, g, b) = pixel(column + dx, row + dy);
                sum = (sum.0 + r, sum.1 + g, sum.2 + b);
            }
            let (r, g, b) = (sum.0 / 4, sum.1 / 4, sum.2 / 4);
            u.push((((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128).clamp(0, 255) as u8);
            v.push((((112 * r - 94 * g - 18 * b + 128) >> 8) + 128).clamp(0, 255) as u8);
        }
    }
    Some(frame(even_w, even_h, y, u, v))
}

#[cfg(test)]
mod tests;
