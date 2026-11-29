//! Képek a vágólapon: a hálózaton mindig PNG megy (Windows ↔ macOS is),
//! Windowson a CF_DIB formátumból/ba alakítjuk.

/// CF_DIB (BITMAPINFOHEADER + pixelek) → PNG
pub fn dib_to_png(d: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |o: usize| d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let i32_at = |o: usize| u32_at(o).map(|v| v as i32);
    let u16_at = |o: usize| d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let hsize = u32_at(0)? as usize;
    let w = i32_at(4)?;
    let h = i32_at(8)?;
    let bpp = u16_at(14)? as usize;
    let comp = u32_at(16)?;
    if w <= 0 || h == 0 || w > 32768 || h.abs() > 32768 || !(bpp == 24 || bpp == 32) || !(comp == 0 || comp == 3) {
        return None;
    }
    let (w, top_down, hh) = (w as usize, h < 0, h.unsigned_abs() as usize);
    let mut off = hsize;
    if comp == 3 && hsize == 40 {
        off += 12; // színmaszkok
    }
    let stride = (w * bpp).div_ceil(32) * 4;
    if d.len() < off + stride * hh {
        return None;
    }
    let px = &d[off..];
    let bytes = bpp / 8;
    let mut rgba = vec![0u8; w * hh * 4];
    let mut any_alpha = false;
    for y in 0..hh {
        let sy = if top_down { y } else { hh - 1 - y };
        let row = &px[sy * stride..sy * stride + w * bytes];
        for x in 0..w {
            let s = &row[x * bytes..x * bytes + bytes];
            let o = (y * w + x) * 4;
            rgba[o] = s[2];
            rgba[o + 1] = s[1];
            rgba[o + 2] = s[0];
            rgba[o + 3] = if bytes == 4 { s[3] } else { 255 };
            any_alpha |= bytes == 4 && s[3] != 0;
        }
    }
    if !any_alpha {
        for a in rgba.iter_mut().skip(3).step_by(4) {
            *a = 255;
        }
    }
    encode_png(w as u32, hh as u32, &rgba)
}

pub fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut wr = enc.write_header().ok()?;
        wr.write_image_data(rgba).ok()?;
    }
    Some(out)
}

/// PNG → RGBA8 (szélesség, magasság, pixelek)
pub fn decode_png(p: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(p));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0u8; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let (w, h) = (info.width, info.height);
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::GrayscaleAlpha => buf.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        _ => return None,
    };
    Some((w, h, rgba))
}

/// PNG → CF_DIB (32 bit, alulról felfelé)
pub fn png_to_dib(p: &[u8]) -> Option<Vec<u8>> {
    let (w, h, rgba) = decode_png(p)?;
    let (w, h) = (w as usize, h as usize);
    let mut d = Vec::with_capacity(40 + w * h * 4);
    d.extend_from_slice(&40u32.to_le_bytes());
    d.extend_from_slice(&(w as i32).to_le_bytes());
    d.extend_from_slice(&(h as i32).to_le_bytes());
    d.extend_from_slice(&1u16.to_le_bytes());
    d.extend_from_slice(&32u16.to_le_bytes());
    d.extend_from_slice(&0u32.to_le_bytes());
    d.extend_from_slice(&((w * h * 4) as u32).to_le_bytes());
    d.extend_from_slice(&[0u8; 16]);
    for y in (0..h).rev() {
        for x in 0..w {
            let o = (y * w + x) * 4;
            d.extend_from_slice(&[rgba[o + 2], rgba[o + 1], rgba[o], rgba[o + 3]]);
        }
    }
    Some(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        // 3x2 kép, 24 bit, alulról felfelé (sor-kitöltéssel)
        let (w, h) = (3usize, 2usize);
        let stride = (w * 24).div_ceil(32) * 4;
        let mut d = vec![0u8; 40];
        d[0..4].copy_from_slice(&40u32.to_le_bytes());
        d[4..8].copy_from_slice(&(w as i32).to_le_bytes());
        d[8..12].copy_from_slice(&(h as i32).to_le_bytes());
        d[12..14].copy_from_slice(&1u16.to_le_bytes());
        d[14..16].copy_from_slice(&24u16.to_le_bytes());
        let mut px = vec![0u8; stride * h];
        // alsó sor (fájlban első): kék; felső sor: piros
        for x in 0..w {
            px[x * 3] = 255;
            px[stride + x * 3 + 2] = 255;
        }
        d.extend_from_slice(&px);
        let png = dib_to_png(&d).unwrap();
        let (pw, ph, rgba) = decode_png(&png).unwrap();
        assert_eq!((pw, ph), (3, 2));
        assert_eq!(&rgba[0..4], &[255, 0, 0, 255]); // bal felső: piros
        assert_eq!(&rgba[12..16], &[0, 0, 255, 255]); // bal alsó: kék
        let back = png_to_dib(&png).unwrap();
        let png2 = dib_to_png(&back).unwrap();
        assert_eq!(decode_png(&png2).unwrap().2, rgba);
    }
}
