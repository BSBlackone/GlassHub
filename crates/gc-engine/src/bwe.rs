//! Saját sávszélesség-becslés (REMB) a telefon felé.
//!
//! A webrtc-rs TWCC visszajelzésében az érkezési idők csak a csomag feldolgozásakor születnek, ezért
//! a telefon (Chrome GCC) torlódásnak látta a feldolgozási ingadozást, és a valós hálózat töredékére
//! (gyakran pár Mbit/s-ra) fogta vissza a képet: pixeles kép, kevés képkocka. Helyette mi mondjuk meg
//! a felső határt: amíg nem épül sor a hálózatban, gyorsan a maximumra engedjük; ha a késés tartósan
//! nő (sor épül), a ténylegesen beérkező sebesség alá vágunk. A csomagvesztésre a telefon saját
//! veszteség alapú szabályozója reagál.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const MAX_BPS: f64 = 40_000_000.0;
const MIN_BPS: f64 = 600_000.0;

pub struct Bwe {
    t0: Instant,
    /// (érkezés ms, bájtok) az utolsó ~1 mp-ből
    recv: VecDeque<(f64, usize)>,
    /// (érkezés ms, késés ms) mintavétel képkockánként
    delay: VecDeque<(f64, f64)>,
    /// képkocka időbélyeg kibontása
    last_ts: Option<u32>,
    ts_ext: i64,
    est: f64,
    last_cut: f64,
    last_tick: f64,
}

impl Bwe {
    pub fn new() -> Self {
        Bwe { t0: Instant::now(), recv: VecDeque::new(), delay: VecDeque::new(), last_ts: None, ts_ext: 0, est: MAX_BPS, last_cut: -1e9, last_tick: 0.0 }
    }

    fn now(&self) -> f64 {
        self.t0.elapsed().as_secs_f64() * 1000.0
    }

    /// minden beérkezett RTP csomagnál
    pub fn on_packet(&mut self, ts: u32, bytes: usize) {
        let now = self.now();
        self.recv.push_back((now, bytes + 40));
        while self.recv.front().map(|f| now - f.0 > 1000.0).unwrap_or(false) {
            self.recv.pop_front();
        }
        // új képkocka első csomagja: egyirányú késés (eltolással) = érkezés − küldési időbélyeg
        if self.last_ts != Some(ts) {
            match self.last_ts {
                None => self.ts_ext = ts as i64,
                Some(l) => self.ts_ext += ts.wrapping_sub(l) as i32 as i64,
            }
            self.last_ts = Some(ts);
            let d = now - self.ts_ext as f64 / 90.0;
            self.delay.push_back((now, d));
            while self.delay.front().map(|f| now - f.0 > 10_000.0).unwrap_or(false) {
                self.delay.pop_front();
            }
        }
    }

    /// beérkező sebesség (bit/s) az utolsó másodpercben
    pub fn rate(&self) -> f64 {
        let n: usize = self.recv.iter().map(|r| r.1).sum();
        let span = self.recv.front().map(|f| (self.now() - f.0).max(250.0)).unwrap_or(1000.0);
        n as f64 * 8.0 * 1000.0 / span
    }

    /// a sorban állás becslése (ms): az utolsó 300 ms átlagos késése a 10 mp-es minimumhoz képest
    pub fn queuing(&self) -> f64 {
        let now = self.now();
        let base = self.delay.iter().map(|d| d.1).fold(f64::INFINITY, f64::min);
        let recent: Vec<f64> = self.delay.iter().filter(|d| now - d.0 <= 300.0).map(|d| d.1).collect();
        if recent.is_empty() || !base.is_finite() {
            return 0.0;
        }
        recent.iter().sum::<f64>() / recent.len() as f64 - base
    }

    /// ~250 ms-onként: az új felső határ, ha küldeni kell
    pub fn tick(&mut self) -> Option<f64> {
        let now = self.now();
        if now - self.last_tick < 250.0 {
            return None;
        }
        let dt = (now - self.last_tick) / 1000.0;
        self.last_tick = now;
        let q = self.queuing();
        let rate = self.rate();
        if q > 70.0 && now - self.last_cut > 600.0 && rate > 0.0 {
            // sor épül: a ténylegesen átjutó sebesség alá
            self.est = (rate * 0.85).max(MIN_BPS);
            self.last_cut = now;
        } else if q < 30.0 && now - self.last_cut > 1000.0 {
            // szabad az út: gyors emelés (másodpercenként ~×1.6, de legfeljebb a beérkező kétszeresére)
            let up = self.est * 1.6f64.powf(dt);
            self.est = up.min((rate * 2.0).max(self.est)).min(MAX_BPS);
            if rate < 300_000.0 {
                self.est = self.est.max(4_000_000.0); // indulás / szünet után ne ragadjon lent
            }
        }
        Some(self.est)
    }
}

impl Default for Bwe {
    fn default() -> Self {
        Self::new()
    }
}

pub const TICK: Duration = Duration::from_millis(250);
