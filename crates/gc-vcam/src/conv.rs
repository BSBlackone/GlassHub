//! Képkocka átalakítás: NV12 forrás (tetszőleges méret) → a kért méret és formátum
//! (középre vágás a képarány megtartásával, bilineáris méretezés), valamint a várakozó kép.
use crate::fmt::{Fmt, Sub};

/// előre számolt mintavételi táblázat egy tengelyre (forrás index + 8 bites tört)
fn axis(dst: usize, src_off: usize, src_len: usize, src_max: usize) -> Vec<(u32, u32, u16)> {
    let scale = src_len as f64 / dst as f64;
    (0..dst)
        .map(|i| {
            let s = (src_off as f64 + (i as f64 + 0.5) * scale - 0.5).max(0.0);
            let i0 = (s.floor() as usize).min(src_max - 1);
            let i1 = (i0 + 1).min(src_max - 1);
            let f = ((s - i0 as f64) * 256.0).round().clamp(0.0, 256.0) as u16;
            (i0 as u32, i1 as u32, f)
        })
        .collect()
}

pub struct Scaler {
    key: (usize, usize, usize, usize),
    yx: Vec<(u32, u32, u16)>,
    yy: Vec<(u32, u32, u16)>,
    cx: Vec<(u32, u32, u16)>,
    cy: Vec<(u32, u32, u16)>,
    /// méretezett NV12 köztes kép
    tmp: Vec<u8>,
}

impl Scaler {
    pub fn new() -> Self {
        Scaler { key: (0, 0, 0, 0), yx: vec![], yy: vec![], cx: vec![], cy: vec![], tmp: vec![] }
    }

    fn prepare(&mut self, sw: usize, sh: usize, dw: usize, dh: usize) {
        if self.key == (sw, sh, dw, dh) {
            return;
        }
        self.key = (sw, sh, dw, dh);
        // középre vágás: a cél képarányát vágjuk ki a forrásból
        let (mut cw, mut ch) = (sw, sh);
        if sw * dh > dw * sh {
            cw = (sh * dw / dh).max(2) & !1;
        } else {
            ch = (sw * dh / dw).max(2) & !1;
        }
        let (ox, oy) = (((sw - cw) / 2) & !1, ((sh - ch) / 2) & !1);
        self.yx = axis(dw, ox, cw, sw);
        self.yy = axis(dh, oy, ch, sh);
        self.cx = axis(dw / 2, ox / 2, cw / 2, sw / 2);
        self.cy = axis(dh / 2, oy / 2, ch / 2, sh / 2);
        self.tmp = vec![0; dw * dh * 3 / 2];
    }

    /// NV12 (y, uv síkok, sor-lépés = szélesség) → méretezett NV12 a self.tmp-be
    fn scale(&mut self, src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) {
        self.prepare(sw, sh, dw, dh);
        let (sy, suv) = src.split_at(sw * sh);
        let (dy, duv) = self.tmp.split_at_mut(dw * dh);
        for (oy, &(r0, r1, fy)) in self.yy.iter().enumerate() {
            let a = &sy[r0 as usize * sw..][..sw];
            let b = &sy[r1 as usize * sw..][..sw];
            let out = &mut dy[oy * dw..][..dw];
            let fy = fy as u32;
            for (o, &(c0, c1, fx)) in out.iter_mut().zip(self.yx.iter()) {
                let fx = fx as u32;
                let t = a[c0 as usize] as u32 * (256 - fx) + a[c1 as usize] as u32 * fx;
                let u = b[c0 as usize] as u32 * (256 - fx) + b[c1 as usize] as u32 * fx;
                *o = ((t * (256 - fy) + u * fy + 32768) >> 16) as u8;
            }
        }
        let (scw, dcw) = (sw / 2, dw / 2);
        for (oy, &(r0, r1, fy)) in self.cy.iter().enumerate() {
            let a = &suv[r0 as usize * sw..][..sw];
            let b = &suv[r1 as usize * sw..][..sw];
            let out = &mut duv[oy * dw..][..dw];
            let fy = fy as u32;
            for (ox, &(c0, c1, fx)) in self.cx.iter().enumerate().take(dcw) {
                let fx = fx as u32;
                let (c0, c1) = ((c0 as usize).min(scw - 1) * 2, (c1 as usize).min(scw - 1) * 2);
                for k in 0..2 {
                    let t = a[c0 + k] as u32 * (256 - fx) + a[c1 + k] as u32 * fx;
                    let u = b[c0 + k] as u32 * (256 - fx) + b[c1 + k] as u32 * fx;
                    out[ox * 2 + k] = ((t * (256 - fy) + u * fy + 32768) >> 16) as u8;
                }
            }
        }
    }

    /// forrás NV12 → cél formátum az out pufferbe
    pub fn convert(&mut self, src: &[u8], sw: usize, sh: usize, f: &Fmt, out: &mut [u8]) {
        let (dw, dh) = (f.w as usize, f.h as usize);
        if out.len() < f.size() || src.len() < sw * sh * 3 / 2 {
            return;
        }
        let same = sw == dw && sh == dh;
        if same && f.sub == Sub::Nv12 {
            out[..dw * dh * 3 / 2].copy_from_slice(&src[..dw * dh * 3 / 2]);
            return;
        }
        if same {
            pack(src, dw, dh, f, out);
        } else {
            self.scale(src, sw, sh, dw, dh);
            let tmp = std::mem::take(&mut self.tmp);
            pack(&tmp, dw, dh, f, out);
            self.tmp = tmp;
        }
    }
}

fn pack(nv: &[u8], w: usize, h: usize, f: &Fmt, out: &mut [u8]) {
    let (y, uv) = nv.split_at(w * h);
    match f.sub {
        Sub::Nv12 => out[..w * h * 3 / 2].copy_from_slice(&nv[..w * h * 3 / 2]),
        Sub::I420 => {
            out[..w * h].copy_from_slice(y);
            let (u, v) = out[w * h..].split_at_mut(w * h / 4);
            for (i, c) in uv[..w * h / 2].chunks_exact(2).enumerate() {
                u[i] = c[0];
                v[i] = c[1];
            }
        }
        Sub::Yuy2 => {
            for r in 0..h {
                let yr = &y[r * w..][..w];
                let cr = &uv[(r / 2) * w..][..w];
                let o = &mut out[r * w * 2..][..w * 2];
                for x in (0..w).step_by(2) {
                    o[x * 2] = yr[x];
                    o[x * 2 + 1] = cr[x];
                    o[x * 2 + 2] = yr[x + 1];
                    o[x * 2 + 3] = cr[x + 1];
                }
            }
        }
        Sub::Rgb24 => {
            let stride = f.rgb_stride();
            for r in 0..h {
                let orow = if f.bottom_up { h - 1 - r } else { r };
                let o = &mut out[orow * stride..][..w * 3];
                let yr = &y[r * w..][..w];
                let cr = &uv[(r / 2) * w..][..w];
                for x in 0..w {
                    let c = (yr[x] as i32 - 16).max(0) * 298;
                    let d = cr[x & !1] as i32 - 128;
                    let e = cr[(x & !1) + 1] as i32 - 128;
                    let rr = (c + 409 * e + 128) >> 8;
                    let gg = (c - 100 * d - 208 * e + 128) >> 8;
                    let bb = (c + 516 * d + 128) >> 8;
                    o[x * 3] = bb.clamp(0, 255) as u8;
                    o[x * 3 + 1] = gg.clamp(0, 255) as u8;
                    o[x * 3 + 2] = rr.clamp(0, 255) as u8;
                }
            }
        }
    }
}

/// BGRA (felülről lefelé) → NV12, BT.601 korlátozott tartomány
pub fn bgra_to_nv12(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 3 / 2];
    let (y, uv) = out.split_at_mut(w * h);
    for r in 0..h {
        for x in 0..w {
            let p = &src[(r * w + x) * 4..];
            let (b, g, rr) = (p[0] as i32, p[1] as i32, p[2] as i32);
            y[r * w + x] = (((66 * rr + 129 * g + 25 * b + 128) >> 8) + 16).clamp(0, 255) as u8;
        }
    }
    for r in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let (mut b, mut g, mut rr) = (0i32, 0i32, 0i32);
            for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let p = &src[((r + dy) * w + x + dx) * 4..];
                b += p[0] as i32;
                g += p[1] as i32;
                rr += p[2] as i32;
            }
            let (b, g, rr) = (b / 4, g / 4, rr / 4);
            let i = (r / 2) * w + x;
            uv[i] = (((-38 * rr - 74 * g + 112 * b + 128) >> 8) + 128).clamp(0, 255) as u8;
            uv[i + 1] = (((112 * rr - 94 * g - 18 * b + 128) >> 8) + 128).clamp(0, 255) as u8;
        }
    }
    out
}

/// a várakozó kép háttere (sötét üveges színátmenet, lila és türkiz fényfoltokkal)
pub fn background(w: usize, h: usize) -> Vec<u8> {
    let mut px = vec![0u8; w * h * 4];
    let blobs = [
        (0.22, 0.30, 0.42, [124.0, 92.0, 255.0], 0.55),
        (0.80, 0.72, 0.45, [34.0, 211.0, 238.0], 0.35),
        (0.70, 0.18, 0.30, [236.0, 72.0, 153.0], 0.25),
    ];
    for r in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, r as f32 / h as f32);
            let t = (u * 0.6 + v * 0.4).clamp(0.0, 1.0);
            let mut c = [7.0 + 18.0 * t, 7.0 + 6.0 * t, 26.0 + 30.0 * t];
            for (bx, by, rad, col, a) in blobs {
                let d = (((u - bx) * 16.0 / 9.0).powi(2) + (v - by).powi(2)).sqrt() / rad;
                let k = (1.0 - d).max(0.0).powi(2) * a;
                for i in 0..3 {
                    c[i] += (col[i] - c[i]) * k;
                }
            }
            // finom zaj a sávosodás ellen
            let n = ((x.wrapping_mul(73856093) ^ r.wrapping_mul(19349663)) % 7) as f32 - 3.0;
            let p = &mut px[(r * w + x) * 4..][..4];
            p[0] = (c[2] + n).clamp(0.0, 255.0) as u8;
            p[1] = (c[1] + n).clamp(0.0, 255.0) as u8;
            p[2] = (c[0] + n).clamp(0.0, 255.0) as u8;
            p[3] = 255;
        }
    }
    px
}
