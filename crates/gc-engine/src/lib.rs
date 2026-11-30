//! GlassCam motor: a telefon képe WebRTC-n érkezik, OpenH264 dekódolja, majd a virtuális kamera
//! közös memóriájába kerül (bármely program "GlassCam" kameraként látja). A telefon mikrofonja
//! opcionálisan a VB-CABLE virtuális kábelre szól (mikrofonként jelenik meg).

pub mod bwe;
pub mod compose;
pub mod decode;
pub mod fx;
pub mod jitter;
pub mod mic;
mod rtc;
pub mod shm;
#[cfg(windows)]
mod win;

use compose::{Layout, Mode};
use decode::{Preview, Stats, VideoOut};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;

pub use rtc::IceServer;
pub use webrtc::ice_transport::ice_candidate::RTCIceCandidateInit;

pub trait Emit: Send + Sync {
    fn emit(&self, event: &str, payload: Value);
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Opts {
    pub mode: Mode,
    #[serde(default)]
    pub rotate: u32,
    #[serde(default)]
    pub mirror: bool,
    /// kimeneti képmagasság (1080 vagy 720)
    #[serde(default = "d1080")]
    pub out_height: u32,
    #[serde(default)]
    pub mic: bool,
}
fn d1080() -> u32 {
    1080
}

fn layout(o: &Opts) -> Layout {
    let (w, h) = if o.out_height <= 720 { (1280, 720) } else { (1920, 1080) };
    Layout { mode: o.mode, rotate: o.rotate % 360 / 90 * 90, mirror: o.mirror, out_w: w, out_h: h }
}

pub struct Engine {
    rt: Handle,
    emit: Arc<dyn Emit>,
    out: Arc<VideoOut>,
    peer: tokio::sync::Mutex<Option<Arc<rtc::Peer>>>,
    mic_on: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    shm_err: Option<String>,
    prev_stats: Mutex<(Instant, u64, u64, u64)>,
    started: AtomicU64,
}

impl Engine {
    pub fn new(rt: Handle, emit: Arc<dyn Emit>) -> Arc<Engine> {
        let (writer, shm_err) = match shm::Writer::open() {
            Ok(w) => (Some(Arc::new(w)), None),
            Err(e) => {
                log::warn!("{e}");
                (None, Some(e))
            }
        };
        let out = Arc::new(VideoOut {
            layout: Mutex::new(layout(&Opts { mode: Mode::Fill, rotate: 0, mirror: false, out_height: 1080, mic: false })),
            writer,
            preview: Mutex::new(Preview { seq: 0, w: 0, h: 0, data: vec![] }),
            stats: Stats::default(),
            pro: Mutex::new(fx::ProCfg::default()),
            mask: Mutex::new(fx::Mask::new()),
            seg: Mutex::new(Preview { seq: 0, w: 0, h: 0, data: vec![] }),
        });
        let eng = Arc::new(Engine {
            rt,
            emit,
            out,
            peer: tokio::sync::Mutex::new(None),
            mic_on: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(false)),
            shm_err,
            prev_stats: Mutex::new((Instant::now(), 0, 0, 0)),
            started: AtomicU64::new(0),
        });
        // életjel a virtuális kamerának + "használja-e valaki" figyelés
        let weak = Arc::downgrade(&eng);
        std::thread::Builder::new()
            .name("glasscam-beat".into())
            .spawn(move || {
                let mut last_use = None;
                loop {
                    std::thread::sleep(Duration::from_millis(400));
                    let Some(e) = weak.upgrade() else { break };
                    if let Some(w) = &e.out.writer {
                        w.beat();
                        let st = w.header().state.load(Ordering::Acquire);
                        // nincs friss kép (a telefon szünetel vagy megszakadt) → várakozó kép, nem fagyott kép
                        let last = e.out.stats.last_frame_ms.load(Ordering::Relaxed);
                        if st == shm::proto::STATE_LIVE && shm::now_ms().saturating_sub(last) > 1500 {
                            w.set_state(if e.paused.load(Ordering::Relaxed) { shm::proto::STATE_PAUSED } else { shm::proto::STATE_IDLE });
                        }
                        let u = w.in_use();
                        if last_use != Some(u) {
                            last_use = Some(u);
                            e.emit.emit("cam-use", json!({ "inUse": u }));
                        }
                    }
                }
            })
            .ok();
        eng
    }

    pub fn shm_error(&self) -> Option<String> {
        self.shm_err.clone()
    }

    /// a telefon ajánlata → válasz SDP
    pub async fn offer(&self, sdp: String, ice: Vec<IceServer>) -> Result<String, String> {
        self.close().await;
        self.paused.store(false, Ordering::Relaxed);
        let peer = rtc::Peer::create(ice, self.out.clone(), self.emit.clone(), self.rt.clone(), self.mic_on.clone()).await.map_err(|e| e.to_string())?;
        let ans = peer.answer(sdp).await.map_err(|e| e.to_string())?;
        *self.peer.lock().await = Some(peer);
        self.started.store(shm::now_ms(), Ordering::Relaxed);
        Ok(ans)
    }

    pub async fn candidate(&self, c: RTCIceCandidateInit) -> Result<(), String> {
        let p = self.peer.lock().await.clone();
        match p {
            Some(p) => p.candidate(c).await.map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }

    pub async fn send(&self, data: String) -> Result<(), String> {
        let p = self.peer.lock().await.clone();
        match p {
            Some(p) => p.send(data).await.map_err(|e| e.to_string()),
            None => Err("nincs kapcsolat".into()),
        }
    }

    pub async fn close(&self) {
        let p = self.peer.lock().await.take();
        if let Some(p) = p {
            p.close().await;
        }
        if let Some(w) = &self.out.writer {
            w.set_state(shm::proto::STATE_IDLE);
        }
        self.out.stats.last_frame_ms.store(0, Ordering::Relaxed);
    }

    pub fn set_opts(&self, o: Opts) {
        *self.out.layout.lock().unwrap() = layout(&o);
        self.mic_on.store(o.mic, Ordering::Relaxed);
    }

    /// a telefon jelzi, hogy szünetelteti a kamerát
    pub fn set_paused(&self, p: bool) {
        self.paused.store(p, Ordering::Relaxed);
        if p {
            if let Some(w) = &self.out.writer {
                w.set_state(shm::proto::STATE_PAUSED);
            }
        }
    }

    /// előnézet: [seq u64 LE][szélesség u16][magasság u16] + RGBA, vagy üres, ha nincs újabb a `since`-nél
    pub fn preview(&self, since: u64) -> Vec<u8> {
        let p = self.out.preview.lock().unwrap();
        if p.seq == since || p.data.is_empty() {
            return vec![];
        }
        let mut v = Vec::with_capacity(12 + p.data.len());
        v.extend_from_slice(&p.seq.to_le_bytes());
        v.extend_from_slice(&(p.w as u16).to_le_bytes());
        v.extend_from_slice(&(p.h as u16).to_le_bytes());
        v.extend_from_slice(&p.data);
        v
    }

    /// GlassCam Pro beállítások
    pub fn set_pro(&self, c: fx::ProCfg) {
        *self.out.pro.lock().unwrap() = c;
    }

    /// kis kép a szegmentáláshoz: [seq u64][w u16][h u16] + RGBA, vagy üres
    pub fn pro_frame(&self, since: u64) -> Vec<u8> {
        let p = self.out.seg.lock().unwrap();
        if p.seq == since || p.data.is_empty() || !self.out.pro.lock().unwrap().wants_mask() {
            return vec![];
        }
        let mut v = Vec::with_capacity(12 + p.data.len());
        v.extend_from_slice(&p.seq.to_le_bytes());
        v.extend_from_slice(&(fx::SEG_W as u16).to_le_bytes());
        v.extend_from_slice(&(fx::SEG_H as u16).to_le_bytes());
        v.extend_from_slice(&p.data);
        v
    }

    /// szegmentálási maszk a felülettől: [w u16][h u16] + w×h bájt (255 = ember)
    pub fn pro_mask(&self, b: &[u8]) {
        if b.len() < 4 {
            return;
        }
        let w = u16::from_le_bytes([b[0], b[1]]) as usize;
        let h = u16::from_le_bytes([b[2], b[3]]) as usize;
        self.out.mask.lock().unwrap().update(w, h, &b[4..]);
    }

    pub async fn stats(&self) -> Value {
        let s = &self.out.stats;
        let (fo, fi, by) = (s.frames_out.load(Ordering::Relaxed), s.frames_in.load(Ordering::Relaxed), s.bytes.load(Ordering::Relaxed));
        let (fps, kbps) = {
            let mut p = self.prev_stats.lock().unwrap();
            let dt = p.0.elapsed().as_secs_f64().max(0.001);
            let r = ((fo.saturating_sub(p.1)) as f64 / dt, (by.saturating_sub(p.3)) as f64 * 8.0 / dt / 1000.0);
            *p = (Instant::now(), fo, fi, by);
            r
        };
        let l = *self.out.layout.lock().unwrap();
        let info = match self.peer.lock().await.clone() {
            Some(p) => p.info().await,
            None => json!({}),
        };
        json!({
            "fps": (fps * 10.0).round() / 10.0,
            "kbps": kbps.round(),
            "inW": s.in_w.load(Ordering::Relaxed),
            "inH": s.in_h.load(Ordering::Relaxed),
            "outW": l.out_w, "outH": l.out_h,
            "decodeMs": s.dec_us.load(Ordering::Relaxed) as f64 / 1000.0,
            "bweKbps": s.bwe_kbps.load(Ordering::Relaxed),
            "queueMs": s.queue_ms.load(Ordering::Relaxed),
            "skipped": s.skipped.load(Ordering::Relaxed),
            "presentMs": s.comp_us.load(Ordering::Relaxed) as f64 / 1000.0,
            "fxMs": s.fx_us.load(Ordering::Relaxed) as f64 / 1000.0,
            "dropped": s.dropped.load(Ordering::Relaxed),
            "keyframes": s.keyframes.load(Ordering::Relaxed),
            "plis": s.plis.load(Ordering::Relaxed),
            "inUse": self.out.writer.as_ref().map(|w| w.in_use()).unwrap_or(false),
            "rtt": info["rtt"],
            "route": info["route"],
        })
    }

    pub fn mic_status(&self) -> Value {
        mic::status()
    }
}

/// QR-kód SVG útvonal (1 egység = 1 modul) + méret
pub fn qr_svg(text: &str) -> Option<(String, i32)> {
    use qrcodegen::{QrCode, QrCodeEcc};
    let qr = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let n = qr.size();
    let mut d = String::new();
    for y in 0..n {
        let mut x = 0;
        while x < n {
            if qr.get_module(x, y) {
                let s = x;
                while x < n && qr.get_module(x, y) {
                    x += 1;
                }
                d.push_str(&format!("M{s} {y}h{}v1h-{}z", x - s, x - s));
            } else {
                x += 1;
            }
        }
    }
    Some((d, n))
}
