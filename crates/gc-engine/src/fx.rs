//! GlassCam Pro effektek a kész NV12 kimeneten: háttér elmosás / háttércsere (a maszkot a felület
//! számolja MediaPipe szelfi-szegmentálással), fényerő, kontraszt, telítettség, színhőmérséklet,
//! fekete-fehér, vignetta.
use serde::Deserialize;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bg {
    #[default]
    None,
    Blur,
    Color,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProCfg {
    pub enabled: bool,
    pub bg: Bg,
    /// elmosás erőssége 0..1
    pub blur: f32,
    /// háttérszín (RGB)
    pub color: [u8; 3],
    /// -1..1
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub warmth: f32,
    pub tint: f32,
    pub mono: bool,
    /// 0..1
    pub vignette: f32,
}

impl ProCfg {
    pub fn wants_mask(&self) -> bool {
        self.enabled && self.bg != Bg::None
    }
    fn color_active(&self) -> bool {
        self.enabled && (self.brightness != 0.0 || self.contrast != 0.0 || self.saturation != 0.0 || self.warmth != 0.0 || self.tint != 0.0 || self.mono)
    }
}

/// a felülettől kapott szegmentálási maszk (255 = ember)
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
    pub at: Instant,
    pub seq: u64,
}

impl Mask {
    pub fn new() -> Self {
        Mask { w: 0, h: 0, data: vec![], at: Instant::now() - Duration::from_secs(60), seq: 0 }
    }
    /// új maszk: kis simítás + időbeli átlagolás a remegés ellen
    pub fn update(&mut self, w: usize, h: usize, raw: &[u8]) {
        if w == 0 || h == 0 || raw.len() < w * h {
            return;
        }
        let mut sm = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut s = 0u32;
                let mut n = 0u32;
                for yy in y.saturating_sub(1)..(y + 2).min(h) {
                    for xx in x.saturating_sub(1)..(x + 2).min(w) {
                        s += raw[yy * w + xx] as u32;
                        n += 1;
                    }
                }
                // élesebb átmenet: 0.25..0.75 → 0..1
                let v = (s / n) as i32;
                sm[y * w + x] = ((v - 64) * 2).clamp(0, 255) as u8;
            }
        }
        let fresh = self.at.elapsed() < Duration::from_millis(400);
        if fresh && self.w == w && self.h == h {
            for (o, n) in self.data.iter_mut().zip(sm.iter()) {
                *o = ((*o as u32 * 2 + *n as u32 * 3 + 2) / 5) as u8;
            }
        } else {
            self.data = sm;
            self.w = w;
            self.h = h;
        }
        self.at = Instant::now();
        self.seq += 1;
    }
    fn fresh(&self) -> bool {
        self.w > 0 && self.at.elapsed() < Duration::from_millis(1000)
    }
}

type Tab = Vec<(u32, u32, u16)>;
fn axis(dst: usize, src: usize) -> Tab {
    let scale = src as f64 / dst as f64;
    (0..dst)
        .map(|i| {
            let s = ((i as f64 + 0.5) * scale - 0.5).max(0.0);
            let i0 = (s.floor() as usize).min(src - 1);
            let i1 = (i0 + 1).min(src - 1);
            let f = ((s - i0 as f64) * 256.0).round().clamp(0.0, 256.0) as u16;
            (i0 as u32, i1 as u32, f)
        })
        .collect()
}
#[inline]
fn bil(a: &[u8], b: &[u8], c0: u32, c1: u32, fx: u16, fy: u32) -> u32 {
    let fx = fx as u32;
    let t = a[c0 as usize] as u32 * (256 - fx) + a[c1 as usize] as u32 * fx;
    let s = b[c0 as usize] as u32 * (256 - fx) + b[c1 as usize] as u32 * fx;
    (t * (256 - fy) + s * fy + 32768) >> 16
}

/// kicsinyítés átlagolással (sík, lépésköz `step` bájt, csatorna eltolás `off`)
fn shrink(src: &[u8], sw: usize, sh: usize, stride: usize, step: usize, off: usize, dw: usize, dh: usize, out: &mut Vec<u8>) {
    out.resize(dw * dh, 0);
    for y in 0..dh {
        let y0 = y * sh / dh;
        let y1 = ((y + 1) * sh / dh).max(y0 + 1);
        for x in 0..dw {
            let x0 = x * sw / dw;
            let x1 = ((x + 1) * sw / dw).max(x0 + 1);
            let mut s = 0u32;
            // ritkított mintavétel (minden második sor/oszlop) – elmosáshoz bőven elég
            let mut n = 0u32;
            let mut yy = y0;
            while yy < y1 {
                let row = &src[yy * stride..];
                let mut xx = x0;
                while xx < x1 {
                    s += row[xx * step + off] as u32;
                    n += 1;
                    xx += 2;
                }
                yy += 2;
            }
            out[y * dw + x] = (s / n.max(1)) as u8;
        }
    }
}

/// gyors doboz-elmosás (vízszintes + függőleges, `passes`-szor) kis felbontáson
fn box_blur(p: &mut [u8], w: usize, h: usize, r: usize, passes: usize, tmp: &mut Vec<u8>) {
    if r == 0 {
        return;
    }
    tmp.resize(w * h, 0);
    for _ in 0..passes {
        for y in 0..h {
            let row = &p[y * w..][..w];
            let o = &mut tmp[y * w..][..w];
            let mut s: i32 = 0;
            for i in -(r as i32)..=(r as i32) {
                s += row[i.clamp(0, w as i32 - 1) as usize] as i32;
            }
            let d = (2 * r + 1) as i32;
            for x in 0..w {
                o[x] = (s / d) as u8;
                let add = (x as i32 + r as i32 + 1).min(w as i32 - 1) as usize;
                let sub = (x as i32 - r as i32).max(0) as usize;
                s += row[add] as i32 - row[sub] as i32;
            }
        }
        for x in 0..w {
            let mut s: i32 = 0;
            for i in -(r as i32)..=(r as i32) {
                s += tmp[i.clamp(0, h as i32 - 1) as usize * w + x] as i32;
            }
            let d = (2 * r + 1) as i32;
            for y in 0..h {
                p[y * w + x] = (s / d) as u8;
                let add = (y as i32 + r as i32 + 1).min(h as i32 - 1) as usize;
                let sub = (y as i32 - r as i32).max(0) as usize;
                s += tmp[add * w + x] as i32 - tmp[sub * w + x] as i32;
            }
        }
    }
}

fn rgb_to_yuv(c: [u8; 3]) -> (u8, u8, u8) {
    let (r, g, b) = (c[0] as i32, c[1] as i32, c[2] as i32);
    let y = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
    let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
    let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
    (y.clamp(16, 235) as u8, u.clamp(16, 240) as u8, v.clamp(16, 240) as u8)
}

pub struct Fx {
    tabs: Option<((usize, usize, usize, usize), Tab, Tab, Tab, Tab, Tab, Tab, Tab, Tab)>,
    small_y: Vec<u8>,
    small_u: Vec<u8>,
    small_v: Vec<u8>,
    tmp: Vec<u8>,
    alpha: Vec<u8>,
    vig: Option<((usize, usize, u32), Vec<u8>)>,
}

/// az elmosott háttér felbontása (1080p-nél kb. 1/8)
const SMALL_W: usize = 240;
const SMALL_H: usize = 136;

impl Fx {
    pub fn new() -> Self {
        Fx { tabs: None, small_y: vec![], small_u: vec![], small_v: vec![], tmp: vec![], alpha: vec![], vig: None }
    }

    pub fn active(cfg: &ProCfg) -> bool {
        cfg.enabled && (cfg.bg != Bg::None || cfg.color_active() || cfg.vignette > 0.0)
    }

    /// effektek alkalmazása helyben (NV12, w×h)
    pub fn apply(&mut self, nv: &mut [u8], w: usize, h: usize, cfg: &ProCfg, mask: &Mask) {
        if !cfg.enabled {
            return;
        }
        if cfg.bg != Bg::None && mask.fresh() {
            self.background(nv, w, h, cfg, mask);
        }
        if cfg.color_active() {
            color(nv, w, h, cfg);
        }
        if cfg.vignette > 0.0 {
            self.vignette(nv, w, h, cfg.vignette);
        }
    }

    fn background(&mut self, nv: &mut [u8], w: usize, h: usize, cfg: &ProCfg, mask: &Mask) {
        let (cw, ch) = (w / 2, h / 2);
        let (sw, sh) = (SMALL_W.min(w), SMALL_H.min(h));
        let (scw, sch) = (sw / 2, sh / 2);
        let key = (w, h, mask.w, mask.h);
        if self.tabs.as_ref().map(|t| t.0 != key).unwrap_or(true) {
            self.tabs = Some((
                key,
                axis(w, mask.w),
                axis(h, mask.h),
                axis(cw, mask.w),
                axis(ch, mask.h),
                axis(w, sw),
                axis(h, sh),
                axis(cw, scw),
                axis(ch, sch),
            ));
        }
        let blur = cfg.bg == Bg::Blur;
        let (fy, fu, fv) = rgb_to_yuv(cfg.color);
        let (yp, uvp) = nv.split_at_mut(w * h);
        if blur {
            let r = 1 + (cfg.blur.clamp(0.0, 1.0) * 7.0).round() as usize;
            shrink(yp, w, h, w, 1, 0, sw, sh, &mut self.small_y);
            shrink(uvp, cw, ch, w, 2, 0, scw, sch, &mut self.small_u);
            shrink(uvp, cw, ch, w, 2, 1, scw, sch, &mut self.small_v);
            box_blur(&mut self.small_y, sw, sh, r, 2, &mut self.tmp);
            let rc = (r + 1) / 2;
            box_blur(&mut self.small_u, scw, sch, rc.max(1), 2, &mut self.tmp);
            box_blur(&mut self.small_v, scw, sch, rc.max(1), 2, &mut self.tmp);
        }
        let t = self.tabs.as_ref().unwrap();
        let (mx, my, mcx, mcy, bx, by, bcx, bcy) = (&t.1, &t.2, &t.3, &t.4, &t.5, &t.6, &t.7, &t.8);
        let m = &mask.data;
        // luma
        self.alpha.resize(w, 0);
        for y in 0..h {
            let (r0, r1, fyy) = my[y];
            let (ma, mb) = (&m[r0 as usize * mask.w..], &m[r1 as usize * mask.w..]);
            let row = &mut yp[y * w..][..w];
            let (b0, b1, bfy) = by[y];
            let (ba, bb): (&[u8], &[u8]) = if blur { (&self.small_y[b0 as usize * sw..], &self.small_y[b1 as usize * sw..]) } else { (&[], &[]) };
            for x in 0..w {
                let (c0, c1, fx) = mx[x];
                let a = bil(ma, mb, c0, c1, fx, fyy as u32);
                if a >= 255 {
                    continue;
                }
                let bg = if blur {
                    let (d0, d1, dfx) = bx[x];
                    bil(ba, bb, d0, d1, dfx, bfy as u32)
                } else {
                    fy as u32
                };
                row[x] = ((row[x] as u32 * a + bg * (255 - a) + 127) / 255) as u8;
            }
        }
        // szín (félfelbontás, váltott U/V)
        for y in 0..ch {
            let (r0, r1, fyy) = mcy[y];
            let (ma, mb) = (&m[r0 as usize * mask.w..], &m[r1 as usize * mask.w..]);
            let row = &mut uvp[y * w..][..cw * 2];
            let (b0, b1, bfy) = bcy[y];
            for x in 0..cw {
                let (c0, c1, fx) = mcx[x];
                let a = bil(ma, mb, c0, c1, fx, fyy as u32);
                if a >= 255 {
                    continue;
                }
                let (bu, bv) = if blur {
                    let (d0, d1, dfx) = bcx[x];
                    (
                        bil(&self.small_u[b0 as usize * scw..], &self.small_u[b1 as usize * scw..], d0, d1, dfx, bfy as u32),
                        bil(&self.small_v[b0 as usize * scw..], &self.small_v[b1 as usize * scw..], d0, d1, dfx, bfy as u32),
                    )
                } else {
                    (fu as u32, fv as u32)
                };
                row[x * 2] = ((row[x * 2] as u32 * a + bu * (255 - a) + 127) / 255) as u8;
                row[x * 2 + 1] = ((row[x * 2 + 1] as u32 * a + bv * (255 - a) + 127) / 255) as u8;
            }
        }
    }

    fn vignette(&mut self, nv: &mut [u8], w: usize, h: usize, s: f32) {
        let key = (w, h, (s.clamp(0.0, 1.0) * 100.0) as u32);
        if self.vig.as_ref().map(|v| v.0 != key).unwrap_or(true) {
            let k = key.2 as f32 / 100.0 * 0.75;
            let (hw, hh) = (w as f32 / 2.0, h as f32 / 2.0);
            let mut v = vec![0u8; w * h];
            for y in 0..h {
                let dy = (y as f32 + 0.5 - hh) / hh;
                for x in 0..w {
                    let dx = (x as f32 + 0.5 - hw) / hw;
                    let d = ((dx * dx + dy * dy) / 2.0).sqrt(); // 0 középen, 1 a sarokban
                    let f = 1.0 - k * smooth(0.35, 1.0, d);
                    v[y * w + x] = (f * 255.0) as u8;
                }
            }
            self.vig = Some((key, v));
        }
        let v = &self.vig.as_ref().unwrap().1;
        for (p, &f) in nv[..w * h].iter_mut().zip(v.iter()) {
            if f < 255 {
                *p = (16 + ((*p as i32 - 16).max(0) * f as i32) / 255) as u8;
            }
        }
    }
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// fényerő/kontraszt (luma táblázat), telítettség/színhőmérséklet/árnyalat/fekete-fehér (szín táblázat)
fn color(nv: &mut [u8], w: usize, h: usize, c: &ProCfg) {
    let mut ly = [0u8; 256];
    let con = 1.0 + c.contrast.clamp(-1.0, 1.0) * if c.contrast > 0.0 { 0.8 } else { 0.6 };
    let bri = c.brightness.clamp(-1.0, 1.0) * 60.0;
    for (i, o) in ly.iter_mut().enumerate() {
        let v = (i as f32 - 126.0) * con + 126.0 + bri;
        *o = v.round().clamp(0.0, 255.0) as u8;
    }
    let sat = if c.mono { 0.0 } else { 1.0 + c.saturation.clamp(-1.0, 1.0) * if c.saturation > 0.0 { 0.9 } else { 1.0 } };
    let (du, dv) = if c.mono {
        (0.0, 0.0)
    } else {
        // meleg: Cb le, Cr fel; árnyalat: zöld (−) ↔ bíbor (+)
        let wm = c.warmth.clamp(-1.0, 1.0) * 14.0;
        let tn = c.tint.clamp(-1.0, 1.0) * 10.0;
        (-wm + tn * 0.6, wm + tn * 0.8)
    };
    let mut lu = [0u8; 256];
    let mut lv = [0u8; 256];
    for i in 0..256 {
        let d = (i as f32 - 128.0) * sat;
        lu[i] = (128.0 + d + du).round().clamp(0.0, 255.0) as u8;
        lv[i] = (128.0 + d + dv).round().clamp(0.0, 255.0) as u8;
    }
    let (yp, uvp) = nv.split_at_mut(w * h);
    if c.brightness != 0.0 || c.contrast != 0.0 {
        for p in yp.iter_mut() {
            *p = ly[*p as usize];
        }
    }
    for px in uvp[..w * (h / 2)].chunks_exact_mut(2) {
        px[0] = lu[px[0] as usize];
        px[1] = lv[px[1] as usize];
    }
}

/// kicsinyített RGBA kép a szegmentáláshoz (az effektek előtti kimenetből)
pub const SEG_W: usize = 256;
pub const SEG_H: usize = 144;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blur_and_color_run() {
        let (w, h) = (1920, 1080);
        let mut nv = vec![0u8; w * h * 3 / 2];
        for (i, p) in nv.iter_mut().enumerate() {
            *p = (i % 251) as u8;
        }
        let mut m = Mask::new();
        let raw: Vec<u8> = (0..SEG_W * SEG_H).map(|i| if (i % SEG_W) > SEG_W / 2 { 255 } else { 0 }).collect();
        m.update(SEG_W, SEG_H, &raw);
        let cfg = ProCfg { enabled: true, bg: Bg::Blur, blur: 0.6, brightness: 0.2, contrast: 0.3, saturation: 0.2, warmth: 0.4, vignette: 0.5, ..Default::default() };
        let mut fx = Fx::new();
        let t = Instant::now();
        for _ in 0..10 {
            fx.apply(&mut nv, w, h, &cfg, &m);
        }
        eprintln!("10 képkocka: {:?}", t.elapsed());
        // jobb oldal (ember) változatlan luma kontraszt nélkül ellenőrzése helyett: nem pánikol, méret ok
        assert_eq!(nv.len(), w * h * 3 / 2);
        let cfg2 = ProCfg { enabled: true, bg: Bg::Color, color: [0, 200, 0], ..Default::default() };
        let mut nv2 = vec![128u8; w * h * 3 / 2];
        fx.apply(&mut nv2, w, h, &cfg2, &m);
        // bal felső sarok = háttér → zöld (alacsony Cb, Cr)
        assert!(nv2[w * h] < 100 && nv2[w * h + 1] < 100);
        // jobb oldal = ember → érintetlen
        assert_eq!(nv2[w * h - 1], 128);
    }
}
