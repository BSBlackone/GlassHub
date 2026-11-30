//! Dekódoló szál: H.264 (OpenH264) → elhelyezés a kamera kimenetén → közös memória + előnézet
use crate::compose::{preview_rgba, scale_nv12, Composer, Layout, Plane};
use crate::fx::{Fx, Mask, ProCfg, SEG_H, SEG_W};
use crate::jitter::Frame;
use crate::shm::Writer;
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const PREVIEW_W: usize = 1280;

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
    pub comp_us: AtomicU64,
    pub bwe_kbps: AtomicU64,
    pub queue_ms: AtomicU64,
    /// megjelenítés nélkül átugrott képkockák
    pub skipped: AtomicU64,
}

pub struct Preview {
    pub seq: u64,
    pub w: usize,
    pub h: usize,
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

/// egy dekódolt kép másolata (I420), amit a megjelenítő szál feldolgoz
struct Pic {
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
    strides: (usize, usize, usize),
    w: usize,
    h: usize,
    /// RTP időbélyeg (90 kHz)
    ts: u32,
}

/// a dekódoló és a megjelenítő szál közti "mindig a legfrissebb" kép
struct SlotInner {
    queue: VecDeque<Pic>,
    free: Vec<Pic>,
    stop: bool,
}
struct Slot {
    m: Mutex<SlotInner>,
    cv: Condvar,
}

/// Dekódoló szál. Minden beérkezett képkockát dekódol (a referencialánc így sosem szakad meg),
/// de ha lemaradás van, csak a legfrissebbet adja tovább: alacsony késleltetés, nincs kifagyás.
pub fn run(rx: Receiver<Frame>, out: Arc<VideoOut>, pli: impl Fn() + Send + 'static) {
    let mut dec = match Decoder::new() {
        Ok(d) => d,
        Err(e) => {
            log::warn!("H.264 dekódoló hiba: {e}");
            return;
        }
    };
    let slot = Arc::new(Slot { m: Mutex::new(SlotInner { queue: VecDeque::new(), free: vec![], stop: false }), cv: Condvar::new() });
    let (s2, o2) = (slot.clone(), out.clone());
    let presenter = std::thread::Builder::new().name("glasscam-present".into()).spawn(move || present(s2, o2));
    let mut need_key = true;
    let mut last_pli = Instant::now() - Duration::from_secs(5);
    let mut errors = 0u32;
    let mut ask = |out: &VideoOut| {
        if last_pli.elapsed() > Duration::from_millis(250) {
            last_pli = Instant::now();
            out.stats.plis.fetch_add(1, Ordering::Relaxed);
            pli();
        }
    };
    ask(&out);
    let mut batch: VecDeque<Frame> = VecDeque::new();
    'outer: loop {
        match rx.recv() {
            Ok(f) => batch.push_back(f),
            Err(_) => break,
        }
        while let Ok(f) = rx.try_recv() {
            batch.push_back(f);
        }
        // nagyon nagy lemaradás (pl. a gép elaludt): a következő kulcskockától folytatjuk
        if batch.len() > 90 {
            let keep = batch.iter().rposition(|f| f.key);
            let n = keep.unwrap_or(batch.len());
            out.stats.dropped.fetch_add(n as u64, Ordering::Relaxed);
            batch.drain(..n);
            if keep.is_none() {
                need_key = true;
                ask(&out);
                continue;
            }
        }
        while let Some(f) = batch.pop_front() {
            let last = batch.is_empty();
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
                    st.dec_us.store(t0.elapsed().as_micros() as u64, Ordering::Relaxed);
                    if batch.len() > 3 {
                        // valódi lemaradás: ezt nem jelenítjük meg, hogy utolérjük magunkat
                        st.skipped.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    let _ = last;
                    let (w, h) = yuv.dimensions();
                    let (ys, us, vs) = yuv.strides();
                    let recycled = slot.m.lock().unwrap().free.pop();
                    let mut p = recycled.unwrap_or(Pic { y: vec![], u: vec![], v: vec![], strides: (0, 0, 0), w: 0, h: 0, ts: 0 });
                    let ch = h.div_ceil(2);
                    p.y.clear();
                    p.y.extend_from_slice(&yuv.y()[..ys * (h - 1) + w]);
                    p.u.clear();
                    p.u.extend_from_slice(&yuv.u()[..us * (ch - 1) + w.div_ceil(2)]);
                    p.v.clear();
                    p.v.extend_from_slice(&yuv.v()[..vs * (ch - 1) + w.div_ceil(2)]);
                    p.strides = (ys, us, vs);
                    p.w = w;
                    p.h = h;
                    p.ts = f.ts;
                    let mut g = slot.m.lock().unwrap();
                    if g.stop {
                        break 'outer;
                    }
                    g.queue.push_back(p);
                    while g.queue.len() > 4 {
                        let old = g.queue.pop_front().unwrap();
                        g.free.push(old);
                        st.skipped.fetch_add(1, Ordering::Relaxed); // a megjelenítő nem győzte
                    }
                    drop(g);
                    slot.cv.notify_one();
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
    slot.m.lock().unwrap().stop = true;
    slot.cv.notify_one();
    if let Ok(h) = presenter {
        let _ = h.join();
    }
}

/// Megjelenítő szál: elhelyezés a kamera kimenetén, Pro effektek, közös memória, előnézet
fn present(slot: Arc<Slot>, out: Arc<VideoOut>) {
    let mut comp = Composer::new();
    let mut last_prev = Instant::now() - Duration::from_secs(1);
    let mut prev_buf = Vec::new();
    let mut fx = Fx::new();
    let mut seg_buf = Vec::new();
    let mut last_seg = Instant::now() - Duration::from_secs(1);
    let mut last_shown: Option<(u32, Instant)> = None;
    loop {
        let (pic, backlog) = {
            let mut g = slot.m.lock().unwrap();
            loop {
                if g.stop {
                    return;
                }
                if let Some(p) = g.queue.pop_front() {
                    break (p, g.queue.len());
                }
                g = slot.cv.wait(g).unwrap();
            }
        };
        // egyenletes ütem: ha a hálózat egyszerre hozott több képkockát, a felvételi időközük szerint
        // adjuk ki őket (nem egyszerre, amiből a kamera csak az utolsót látná); nagy lemaradásnál nem várunk
        if let Some((lt, lat)) = last_shown {
            let gap = (pic.ts.wrapping_sub(lt) as i32 as f64 / 90.0).clamp(0.0, 50.0);
            let due = lat + Duration::from_secs_f64(gap / 1000.0 * if backlog >= 2 { 0.85 } else { 0.95 });
            let now = Instant::now();
            if backlog <= 3 && due > now {
                std::thread::sleep(due - now);
            }
        }
        last_shown = Some((pic.ts, Instant::now()));
        let st = &out.stats;
        let t0 = Instant::now();
        let (w, h) = (pic.w, pic.h);
        st.in_w.store(w as u32, Ordering::Relaxed);
        st.in_h.store(h as u32, Ordering::Relaxed);
        let l = *out.layout.lock().unwrap();
        comp.compose(Plane { data: &pic.y, stride: pic.strides.0 }, Plane { data: &pic.u, stride: pic.strides.1 }, Plane { data: &pic.v, stride: pic.strides.2 }, w, h, l);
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
        st.comp_us.store(t0.elapsed().as_micros() as u64, Ordering::Relaxed);
        // éles előnézet a felületnek (NV12, legfeljebb 1280×720, ~30 kép/mp)
        if last_prev.elapsed() >= Duration::from_millis(30) {
            last_prev = Instant::now();
            let (pw, ph) = preview_size(l.out_w, l.out_h);
            scale_nv12(&comp.out, l.out_w, l.out_h, pw, ph, &mut prev_buf);
            let mut p = out.preview.lock().unwrap();
            std::mem::swap(&mut p.data, &mut prev_buf);
            p.w = pw;
            p.h = ph;
            p.seq += 1;
        }
        slot.m.lock().unwrap().free.push(pic);
    }
}

pub fn preview_size(w: usize, h: usize) -> (usize, usize) {
    if w <= PREVIEW_W {
        (w, h)
    } else {
        (PREVIEW_W, (h * PREVIEW_W / w) & !1)
    }
}
