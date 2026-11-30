//! H.264 RTP képkocka-összerakó: sorszám szerint rendezi a csomagokat, megvárja az elveszett
//! csomagok újraküldését (NACK) egy rövid ideig, majd teljes képkockákat ad ki Annex-B formában.
use bytes::Bytes;
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};
use webrtc::rtp::codecs::h264::H264Packet;
use webrtc::rtp::packetizer::Depacketizer;

struct Pkt {
    ts: u32,
    marker: bool,
    payload: Bytes,
    at: Instant,
}

pub struct Frame {
    pub data: Vec<u8>,
    pub key: bool,
    /// előtte csomag veszett el (a dekódolónak kulcskockát kell kérnie)
    pub broken: bool,
    pub ts: u32,
}

pub struct Jitter {
    pkts: BTreeMap<u64, Pkt>,
    next: Option<u64>,
    last_ext: Option<u64>,
    wait: Duration,
    pub lost: u64,
    broken_pending: bool,
    /// hiányzó csomagok: (utolsó kérés ideje, kérések száma)
    nacked: HashMap<u64, (Instant, u8)>,
}

impl Jitter {
    pub fn new() -> Self {
        Jitter { pkts: BTreeMap::new(), next: None, last_ext: None, wait: Duration::from_millis(120), lost: 0, broken_pending: false, nacked: HashMap::new() }
    }

    pub fn set_wait(&mut self, d: Duration) {
        self.wait = d;
    }

    fn unwrap(&mut self, s: u16) -> u64 {
        let ext = match self.last_ext {
            None => (1u64 << 32) + s as u64,
            Some(last) => {
                let base = last & !0xFFFF;
                let cands = [base.wrapping_sub(0x10000) + s as u64, base + s as u64, base + 0x10000 + s as u64];
                *cands.iter().min_by_key(|c| (**c as i64 - last as i64).unsigned_abs()).unwrap()
            }
        };
        if self.last_ext.map(|l| ext > l).unwrap_or(true) {
            self.last_ext = Some(ext);
        }
        ext
    }

    pub fn push(&mut self, seq: u16, ts: u32, marker: bool, payload: Bytes) {
        let ext = self.unwrap(seq);
        if let Some(n) = self.next {
            if ext < n {
                return; // késve érkezett, már továbbléptünk
            }
        } else {
            self.next = Some(ext);
        }
        if self.pkts.len() > 4000 {
            // valami nagyon elcsúszott: újrakezdjük
            self.pkts.clear();
            self.next = Some(ext);
            self.broken_pending = true;
        }
        self.pkts.entry(ext).or_insert(Pkt { ts, marker, payload, at: Instant::now() });
    }

    /// kész képkockák kiadása
    pub fn pop(&mut self, out: &mut Vec<Frame>) {
        loop {
            let Some(start) = self.next else { return };
            // a soron következő csomag hiányzik?
            let mut s = start;
            let mut complete_end = None;
            let mut gap_at = None;
            let start_ts = self.pkts.get(&start).map(|p| p.ts);
            loop {
                match self.pkts.get(&s) {
                    Some(p) => {
                        if start_ts.is_some() && Some(p.ts) != start_ts {
                            // időbélyeg-váltás jelölő bit nélkül: az előző képkocka vége
                            complete_end = Some(s - 1);
                            break;
                        }
                        if p.marker {
                            complete_end = Some(s);
                            break;
                        }
                        s += 1;
                    }
                    None => {
                        gap_at = Some(s);
                        break;
                    }
                }
            }
            if let Some(end) = complete_end {
                if end >= start {
                    self.emit(start, end, out);
                }
                self.next = Some(end + 1);
                continue;
            }
            let gap = gap_at.unwrap();
            // van-e már csomag a hiány után, és mióta várunk rá
            let Some((&after, p)) = self.pkts.range(gap..).next() else { return };
            if p.at.elapsed() < self.wait {
                return;
            }
            // feladjuk: a hiány utáni első új képkocka elejéig mindent eldobunk
            let cur_ts = start_ts.or_else(|| self.pkts.range(..gap).next_back().map(|(_, p)| p.ts));
            let mut resume = None;
            let mut prev_marker = false;
            for (&k, p) in self.pkts.range(after..) {
                if prev_marker || (cur_ts.is_some() && Some(p.ts) != cur_ts) {
                    resume = Some(k);
                    break;
                }
                prev_marker = p.marker;
            }
            let Some(resume) = resume else {
                if p.at.elapsed() > Duration::from_millis(400) {
                    self.lost += self.pkts.len() as u64;
                    self.pkts.clear();
                    self.next = None;
                    self.broken_pending = true;
                }
                return;
            };
            let dropped: Vec<u64> = self.pkts.range(..resume).map(|(k, _)| *k).collect();
            self.lost += (resume - start).saturating_sub(dropped.len() as u64).max(1);
            for k in dropped {
                self.pkts.remove(&k);
            }
            self.next = Some(resume);
            self.broken_pending = true;
        }
    }

    /// újraküldésre kérendő csomagok: csak a még várt hiányok, csomagonként legfeljebb 6-szor,
    /// legfeljebb `interval` időközönként (a webrtc-rs NACK generátora a már feladott csomagokat is
    /// másodpercekig újrakérte 20 ms-onként, ami nagy bitrátán újraküldési vihart okozott)
    pub fn nack_list(&mut self, interval: Duration) -> Vec<u16> {
        let (Some(next), Some(last)) = (self.next, self.last_ext) else {
            self.nacked.clear();
            return vec![];
        };
        self.nacked.retain(|k, _| *k >= next);
        let now = Instant::now();
        let mut out = Vec::new();
        let start = next.max(last.saturating_sub(1500));
        for k in start..last {
            if self.pkts.contains_key(&k) {
                continue;
            }
            let e = self.nacked.entry(k).or_insert((now - interval * 2, 0));
            if e.1 < 6 && now.duration_since(e.0) >= interval {
                e.0 = now;
                e.1 += 1;
                out.push(k as u16);
                if out.len() >= 300 {
                    break;
                }
            }
        }
        out
    }

    fn emit(&mut self, start: u64, end: u64, out: &mut Vec<Frame>) {
        let mut d = H264Packet::default();
        let mut data = Vec::new();
        let mut ts = 0;
        let mut ok = true;
        for k in start..=end {
            if let Some(p) = self.pkts.remove(&k) {
                ts = p.ts;
                match d.depacketize(&p.payload) {
                    Ok(b) => data.extend_from_slice(&b),
                    Err(_) => ok = false,
                }
            }
        }
        if data.is_empty() {
            return;
        }
        let key = has_key(&data);
        out.push(Frame { data, key, broken: std::mem::take(&mut self.broken_pending) || !ok, ts });
    }
}

/// tartalmaz-e IDR szeletet vagy SPS-t (Annex-B)
pub fn has_key(d: &[u8]) -> bool {
    let mut i = 0;
    while i + 3 < d.len() {
        if d[i] == 0 && d[i + 1] == 0 && d[i + 2] == 1 {
            let t = d[i + 3] & 0x1F;
            if t == 5 || t == 7 {
                return true;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    false
}
