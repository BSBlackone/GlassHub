//! Pro effektek próbája: fxdemo <be.rgba 1920x1080> <maszk.bin> <ki.rgba> <bg: blur|color> [szűrő preset json]
use gc_engine::compose::preview_rgba;
use gc_engine::fx::{Fx, Mask, ProCfg};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (w, h) = (1920usize, 1080usize);
    let rgba = std::fs::read(&a[1]).unwrap();
    let mut nv = vec![0u8; w * h * 3 / 2];
    for y in 0..h {
        for x in 0..w {
            let p = &rgba[(y * w + x) * 4..];
            let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
            nv[y * w + x] = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
            if y % 2 == 0 && x % 2 == 0 {
                let o = w * h + (y / 2) * w + x;
                nv[o] = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128) as u8;
                nv[o + 1] = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128) as u8;
            }
        }
    }
    let mb = std::fs::read(&a[2]).unwrap();
    let mw = u16::from_le_bytes([mb[0], mb[1]]) as usize;
    let mh = u16::from_le_bytes([mb[2], mb[3]]) as usize;
    let mut m = Mask::new();
    m.update(mw, mh, &mb[4..]);
    let cfg: ProCfg = serde_json::from_str(&a[4]).unwrap();
    let mut fx = Fx::new();
    let t = std::time::Instant::now();
    fx.apply(&mut nv, w, h, &cfg, &m);
    eprintln!("effekt: {:?}", t.elapsed());
    let mut out = vec![];
    preview_rgba(&nv, w, h, 960, 540, &mut out);
    std::fs::write(&a[3], out).unwrap();
}
