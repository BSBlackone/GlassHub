//! A telefon képének elhelyezése a kamera kimenetén: I420 (tetszőleges méret) → NV12 (pl. 1920×1080).
//! Kitöltés (középre vágás) vagy teljes kép (fekete sávokkal), forgatás (90/180/270°), tükrözés.
//! Bilineáris méretezés előre számolt táblázatokkal.

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Fill,
    Fit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub mode: Mode,
    pub rotate: u32, // 0, 90, 180, 270
    pub mirror: bool,
    pub out_w: usize,
    pub out_h: usize,
}

/// egy forrás sík (sor-lépéssel)
pub struct Plane<'a> {
    pub data: &'a [u8],
    pub stride: usize,
}

type Tab = Vec<(u32, u32, u16)>;

fn axis(dst: usize, src_off: f64, src_len: f64, src_max: usize, rev: bool) -> Tab {
    let scale = src_len / dst as f64;
    (0..dst)
        .map(|i| {
            let i = if rev { dst - 1 - i } else { i };
            let s = (src_off + (i as f64 + 0.5) * scale - 0.5).max(0.0);
            let i0 = (s.floor() as usize).min(src_max - 1);
            let i1 = (i0 + 1).min(src_max - 1);
            let f = ((s - i0 as f64) * 256.0).round().clamp(0.0, 256.0) as u16;
            (i0 as u32, i1 as u32, f)
        })
        .collect()
}

struct Plan {
    key: (usize, usize, Layout),
    // cél téglalap a kimeneten (luma koordináták, párosak)
    dx: usize,
    dy: usize,
    dw: usize,
    dh: usize,
    yx: Tab,
    yy: Tab,
    cx: Tab,
    cy: Tab,
}

pub struct Composer {
    plan: Option<Plan>,
    rot: [Vec<u8>; 3],
    pub out: Vec<u8>,
}

impl Composer {
    pub fn new() -> Self {
        Composer { plan: None, rot: [vec![], vec![], vec![]], out: vec![] }
    }

    fn plan(&mut self, sw: usize, sh: usize, l: Layout) -> &Plan {
        let key = (sw, sh, l);
        if self.plan.as_ref().map(|p| p.key != key).unwrap_or(true) {
            let (ow, oh) = (l.out_w, l.out_h);
            // forrás vágás (kitöltés) vagy cél téglalap (teljes kép)
            let (mut cx0, mut cy0, mut cw, mut ch) = (0.0, 0.0, sw as f64, sh as f64);
            let (mut dx, mut dy, mut dw, mut dh) = (0usize, 0usize, ow, oh);
            let sa = sw as f64 / sh as f64;
            let ta = ow as f64 / oh as f64;
            match l.mode {
                Mode::Fill => {
                    if sa > ta {
                        cw = sh as f64 * ta;
                        cx0 = (sw as f64 - cw) / 2.0;
                    } else {
                        ch = sw as f64 / ta;
                        cy0 = (sh as f64 - ch) / 2.0;
                    }
                }
                Mode::Fit => {
                    if sa > ta {
                        dh = (((ow as f64 / sa) as usize) & !1).clamp(2, oh);
                        dy = ((oh - dh) / 2) & !1;
                    } else {
                        dw = (((oh as f64 * sa) as usize) & !1).clamp(2, ow);
                        dx = ((ow - dw) / 2) & !1;
                    }
                }
            }
            let p = Plan {
                key,
                dx,
                dy,
                dw,
                dh,
                yx: axis(dw, cx0, cw, sw, l.mirror),
                yy: axis(dh, cy0, ch, sh, false),
                cx: axis(dw / 2, cx0 / 2.0, cw / 2.0, (sw + 1) / 2, l.mirror),
                cy: axis(dh / 2, cy0 / 2.0, ch / 2.0, (sh + 1) / 2, false),
            };
            self.plan = Some(p);
        }
        self.plan.as_ref().unwrap()
    }

    /// I420 síkok → self.out (NV12, l.out_w × l.out_h)
    pub fn compose(&mut self, y: Plane, u: Plane, v: Plane, w: usize, h: usize, l: Layout) {
        let (ow, oh) = (l.out_w, l.out_h);
        if self.out.len() != ow * oh * 3 / 2 {
            self.out = vec![0; ow * oh * 3 / 2];
        }
        // forgatás: előbb elforgatjuk a síkokat (egyszerű másolás), utána méretezünk
        let (y, u, v, w, h) = if l.rotate % 360 != 0 {
            let rot = l.rotate % 360;
            let (cw, ch) = ((w + 1) / 2, (h + 1) / 2);
            let mut bufs = std::mem::take(&mut self.rot);
            rotate(&y, w, h, rot, &mut bufs[0]);
            rotate(&u, cw, ch, rot, &mut bufs[1]);
            rotate(&v, cw, ch, rot, &mut bufs[2]);
            self.rot = bufs;
            let (nw, nh) = if rot == 180 { (w, h) } else { (h, w) };
            let (ncw, _nch) = if rot == 180 { (cw, ch) } else { (ch, cw) };
            (
                Plane { data: &self.rot[0][..], stride: nw },
                Plane { data: &self.rot[1][..], stride: ncw },
                Plane { data: &self.rot[2][..], stride: ncw },
                nw,
                nh,
            )
        } else {
            (y, u, v, w, h)
        };
        // a forgatott pufferek kölcsönzése miatt a tervet és a kimenetet külön kezeljük
        let rot_ptrs = (y.data.as_ptr(), y.data.len(), u.data.as_ptr(), u.data.len(), v.data.as_ptr(), v.data.len());
        let (ys, us, vs) = (y.stride, u.stride, v.stride);
        let ydat = unsafe { std::slice::from_raw_parts(rot_ptrs.0, rot_ptrs.1) };
        let udat = unsafe { std::slice::from_raw_parts(rot_ptrs.2, rot_ptrs.3) };
        let vdat = unsafe { std::slice::from_raw_parts(rot_ptrs.4, rot_ptrs.5) };
        let mut out = std::mem::take(&mut self.out);
        {
            let p = self.plan(w, h, l);
            let (oy, ouv) = out.split_at_mut(ow * oh);
            // fekete háttér (teljes kép mód sávjai)
            if p.dw != ow || p.dh != oh {
                oy.fill(16);
                ouv.fill(128);
            }
            let identity = p.dw == w && p.dh == h && p.dx == 0 && p.dy == 0 && !l.mirror && p.yx.first().map(|t| t.2 == 0 && t.0 == 0).unwrap_or(false) && p.yy.first().map(|t| t.2 == 0 && t.0 == 0).unwrap_or(false);
            if identity {
                // azonos méret (pl. 1080p telefon → 1080p kamera): méretezés nélküli másolás
                for r in 0..h {
                    oy[r * ow..][..w].copy_from_slice(&ydat[r * ys..][..w]);
                }
                for r in 0..h / 2 {
                    let (ua, va) = (&udat[r * us..][..w / 2], &vdat[r * vs..][..w / 2]);
                    let o = &mut ouv[r * ow..][..w];
                    for (i, px) in o.chunks_exact_mut(2).enumerate() {
                        px[0] = ua[i];
                        px[1] = va[i];
                    }
                }
            } else {
                // bilineáris méretezés több szálon (sávokra osztva)
                let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 4);
                let ydst = &mut oy[p.dy * ow..(p.dy + p.dh) * ow];
                let cdst = &mut ouv[(p.dy / 2) * ow..(p.dy / 2 + p.dh / 2) * ow];
                let yrows = p.dh.div_ceil(threads).max(1);
                let crows = (p.dh / 2).div_ceil(threads).max(1);
                std::thread::scope(|sc| {
                    for (ci, chunk) in ydst.chunks_mut(yrows * ow).enumerate() {
                        let (yy, yx) = (&p.yy[ci * yrows..], &p.yx);
                        let (dx, dw) = (p.dx, p.dw);
                        sc.spawn(move || {
                            for (row, &(r0, r1, fy)) in chunk.chunks_mut(ow).zip(yy.iter()) {
                                let a = &ydat[r0 as usize * ys..];
                                let b = &ydat[r1 as usize * ys..];
                                let o = &mut row[dx..][..dw];
                                let fy = fy as u32;
                                for (px, &(c0, c1, fx)) in o.iter_mut().zip(yx.iter()) {
                                    let fx = fx as u32;
                                    let t = a[c0 as usize] as u32 * (256 - fx) + a[c1 as usize] as u32 * fx;
                                    let s = b[c0 as usize] as u32 * (256 - fx) + b[c1 as usize] as u32 * fx;
                                    *px = ((t * (256 - fy) + s * fy + 32768) >> 16) as u8;
                                }
                            }
                        });
                    }
                    for (ci, chunk) in cdst.chunks_mut(crows * ow).enumerate() {
                        let (cy, cx) = (&p.cy[ci * crows..], &p.cx);
                        let (dx, dw) = (p.dx, p.dw);
                        sc.spawn(move || {
                            for (row, &(r0, r1, fy)) in chunk.chunks_mut(ow).zip(cy.iter()) {
                                let (ua, ub) = (&udat[r0 as usize * us..], &udat[r1 as usize * us..]);
                                let (va, vb) = (&vdat[r0 as usize * vs..], &vdat[r1 as usize * vs..]);
                                let o = &mut row[dx..][..dw];
                                let fy = fy as u32;
                                for (i, &(c0, c1, fx)) in cx.iter().enumerate() {
                                    let fx = fx as u32;
                                    let (c0, c1) = (c0 as usize, c1 as usize);
                                    let t = ua[c0] as u32 * (256 - fx) + ua[c1] as u32 * fx;
                                    let s = ub[c0] as u32 * (256 - fx) + ub[c1] as u32 * fx;
                                    o[i * 2] = ((t * (256 - fy) + s * fy + 32768) >> 16) as u8;
                                    let t = va[c0] as u32 * (256 - fx) + va[c1] as u32 * fx;
                                    let s = vb[c0] as u32 * (256 - fx) + vb[c1] as u32 * fx;
                                    o[i * 2 + 1] = ((t * (256 - fy) + s * fy + 32768) >> 16) as u8;
                                }
                            }
                        });
                    }
                });
            }
        }
        self.out = out;
    }
}

/// sík forgatása az óramutató járásával (90/180/270)
fn rotate(p: &Plane, w: usize, h: usize, rot: u32, out: &mut Vec<u8>) {
    out.resize(w * h, 0);
    match rot {
        90 => {
            // új méret: h × w; új (x, y) = (h-1-sy, sx)
            for sy in 0..h {
                let row = &p.data[sy * p.stride..][..w];
                let nx = h - 1 - sy;
                for (sx, &px) in row.iter().enumerate() {
                    out[sx * h + nx] = px;
                }
            }
        }
        180 => {
            for sy in 0..h {
                let row = &p.data[sy * p.stride..][..w];
                let o = &mut out[(h - 1 - sy) * w..][..w];
                for (sx, &px) in row.iter().enumerate() {
                    o[w - 1 - sx] = px;
                }
            }
        }
        _ => {
            // 270: új (x, y) = (sy, w-1-sx)
            for sy in 0..h {
                let row = &p.data[sy * p.stride..][..w];
                for (sx, &px) in row.iter().enumerate() {
                    out[(w - 1 - sx) * h + sy] = px;
                }
            }
        }
    }
}

/// NV12 → kisebb NV12 (előnézet): területátlagoló kicsinyítés, éles és nem recés
pub fn scale_nv12(nv: &[u8], w: usize, h: usize, dw: usize, dh: usize, out: &mut Vec<u8>) {
    out.resize(dw * dh * 3 / 2, 0);
    if dw == w && dh == h {
        out.copy_from_slice(&nv[..w * h * 3 / 2]);
        return;
    }
    let (y, uv) = nv.split_at(w * h);
    let (oy, ouv) = out.split_at_mut(dw * dh);
    // minden célpixelhez a forrás [x0, x1) × [y0, y1) tartomány átlaga
    let span = |d: usize, s: usize| -> Vec<(usize, usize)> { (0..d).map(|i| (i * s / d, ((i + 1) * s / d).max(i * s / d + 1).min(s))).collect() };
    let (xs, ys) = (span(dw, w), span(dh, h));
    for (r, &(y0, y1)) in ys.iter().enumerate() {
        let o = &mut oy[r * dw..][..dw];
        for (c, &(x0, x1)) in xs.iter().enumerate() {
            let mut sum = 0u32;
            for sy in y0..y1 {
                for &v in &y[sy * w + x0..sy * w + x1] {
                    sum += v as u32;
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            o[c] = ((sum + n / 2) / n) as u8;
        }
    }
    let (cw, ch, dcw, dch) = (w / 2, h / 2, dw / 2, dh / 2);
    let (xs, ys) = (span(dcw, cw), span(dch, ch));
    for (r, &(y0, y1)) in ys.iter().enumerate() {
        let o = &mut ouv[r * dw..][..dcw * 2];
        for (c, &(x0, x1)) in xs.iter().enumerate() {
            let (mut su, mut sv) = (0u32, 0u32);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    su += uv[sy * w + sx * 2] as u32;
                    sv += uv[sy * w + sx * 2 + 1] as u32;
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            o[c * 2] = ((su + n / 2) / n) as u8;
            o[c * 2 + 1] = ((sv + n / 2) / n) as u8;
        }
    }
}

/// NV12 → kicsinyített RGBA előnézet
pub fn preview_rgba(nv: &[u8], w: usize, h: usize, pw: usize, ph: usize, out: &mut Vec<u8>) {
    out.resize(pw * ph * 4, 0);
    let (y, uv) = nv.split_at(w * h);
    for r in 0..ph {
        let sy = (r * h + h / (2 * ph)) / ph;
        for c in 0..pw {
            let sx = (c * w + w / (2 * pw)) / pw;
            let yy = (y[sy * w + sx] as i32 - 16).max(0) * 298;
            let ci = (sy / 2) * w + (sx & !1);
            let d = uv[ci] as i32 - 128;
            let e = uv[ci + 1] as i32 - 128;
            let o = &mut out[(r * pw + c) * 4..][..4];
            o[0] = ((yy + 409 * e + 128) >> 8).clamp(0, 255) as u8;
            o[1] = ((yy - 100 * d - 208 * e + 128) >> 8).clamp(0, 255) as u8;
            o[2] = ((yy + 516 * d + 128) >> 8).clamp(0, 255) as u8;
            o[3] = 255;
        }
    }
}
