//! Dekódoló szál: H.264 (OpenH264) → elhelyezés a kamera kimenetén → közös memória + előnézet
use crate::compose::{preview_rgba, Composer, Layout, Plane};
use crate::fx::{Fx, Mask, ProCfg, SEG_H, SEG_W};
use crate::jitter::Frame;
use crate::shm::Writer;
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PREVIEW_W: usize = 640;
pub const PREVIEW_H: usize = 360;

#[derive(Default)]
pub struct Stats {
    pub frames_in: AtomicU64,
    pub frames_out: AtomicU64,
    pub dropped: AtomicU64,
    pub keyframes: AtomicU64,
    pub plis: AtomicU64,
    pub dec_us: AtomicU64,
    pub in_w: AtomicU32,
    pub in_h: AtomicU32,
    pub bytes: AtomicU64,
    pub last_frame_ms: AtomicU64,
    pub fx_us: AtomicU64,
}

pub struct Preview {
    pub seq: u64,
    pub data: Vec<u8>,
}

pub struct VideoOut {
    pub layout: Mutex<Layout>,
    pub writer: Option<Arc<Writer>>,
    pub preview: Mutex<Preview>,
    pub stats: Stats,
    /// GlassCam Pro beállítások, szegmentálási maszk és a szegmentáláshoz küldött kis kép
    pub pro: Mutex<ProCfg>,
    pub mask: Mutex<Mask>,
    pub seg: Mutex<Preview>,
}

pub fn run(rx: Receiver<Frame>, out: Arc<VideoOut>, pli: impl Fn() + Send + 'static) {
    let mut dec = match Decoder::new() {
        Ok(d) => d,
        Err(e) => {
            log::warn!("H.264 dekódoló hiba: {e}");
            return;
        }
    };
    let mut comp = Composer::new();
    let mut need_key = true;
    let mut last_pli = Instant::now() - Duration::from_secs(5);
    let mut errors = 0u32;
    let mut last_prev = Instant::now() - Duration::from_secs(1);
    let mut prev_buf = Vec::new();
    let mut fx = Fx::new();
    let mut seg_buf = Vec::new();
    let mut last_seg = Instant::now() - Duration::from_secs(1);
    let mut ask = |out: &VideoOut| {
        if last_pli.elapsed() > Duration::from_millis(350) {
            last_pli = Instant::now();
            out.stats.plis.fetch_add(1, Ordering::Relaxed);
            pli();
        }
    };
    ask(&out);
    while let Ok(f) = rx.recv() {
        let st = &out.stats;
        st.frames_in.fetch_add(1, Ordering::Relaxed);
        if f.key {
            st.keyframes.fetch_add(1, Ordering::Relaxed);
        }
        if f.broken && !f.key {
            need_key = true;
        }
        if need_key && !f.key {
            st.dropped.fetch_add(1, Ordering::Relaxed);
            ask(&out);
            continue;
        }
        let t0 = Instant::now();
        match dec.decode(&f.data) {
            Ok(Some(yuv)) => {
                need_key = false;
                errors = 0;
                let (w, h) = yuv.dimensions();
                let (ys, us, vs) = yuv.strides();
                st.in_w.store(w as u32, Ordering::Relaxed);
                st.in_h.store(h as u32, Ordering::Relaxed);
                let l = *out.layout.lock().unwrap();
                comp.compose(Plane { data: yuv.y(), stride: ys }, Plane { data: yuv.u(), stride: us }, Plane { data: yuv.v(), stride: vs }, w, h, l);
                let cfg = out.pro.lock().unwrap().clone();
                if cfg.wants_mask() && last_seg.elapsed() >= Duration::from_millis(30) {
                    last_seg = Instant::now();
                    preview_rgba(&comp.out, l.out_w, l.out_h, SEG_W, SEG_H, &mut seg_buf);
                    let mut p = out.seg.lock().unwrap();
                    std::mem::swap(&mut p.data, &mut seg_buf);
                    p.seq += 1;
                }
                if Fx::active(&cfg) {
                    let t1 = Instant::now();
                    let m = out.mask.lock().unwrap();
                    fx.apply(&mut comp.out, l.out_w, l.out_h, &cfg, &m);
                    drop(m);
                    st.fx_us.store(t1.elapsed().as_micros() as u64, Ordering::Relaxed);
                } else {
                    st.fx_us.store(0, Ordering::Relaxed);
                }
                if let Some(wr) = &out.writer {
                    wr.write(&comp.out, l.out_w, l.out_h);
                }
                st.frames_out.fetch_add(1, Ordering::Relaxed);
                st.last_frame_ms.store(crate::shm::now_ms(), Ordering::Relaxed);
                st.dec_us.store(t0.elapsed().as_micros() as u64, Ordering::Relaxed);
                // előnézet a felületnek (~20 kép/mp)
                if last_prev.elapsed() >= Duration::from_millis(45) {
                    last_prev = Instant::now();
                    preview_rgba(&comp.out, l.out_w, l.out_h, PREVIEW_W, PREVIEW_H, &mut prev_buf);
                    let mut p = out.preview.lock().unwrap();
                    std::mem::swap(&mut p.data, &mut prev_buf);
                    p.seq += 1;
                }
            }
            Ok(None) => {}
            Err(e) => {
                errors += 1;
                need_key = true;
                st.dropped.fetch_add(1, Ordering::Relaxed);
                log::debug!("dekódolási hiba: {e}");
                ask(&out);
                if errors > 30 {
                    // a dekódoló beragadt: újat kezdünk
                    if let Ok(d) = Decoder::new() {
                        dec = d;
                    }
                    errors = 0;
                }
            }
        }
    }
}
