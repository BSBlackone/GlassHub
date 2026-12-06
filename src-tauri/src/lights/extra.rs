// További RGB felületek az OpenRGB mellett, hogy minden eszköz látszódjon:
//  - Windows Dynamic Lighting (LampArray): a Windows 11 szabványos HID világítású eszközei
//    (újabb Razer, Logitech, Corsair, ASUS, HyperX… billentyűzetek, egerek, headsetek)
//  - Razer Chroma (a Razer Synapse helyi REST felülete, localhost:54235)
//  - SteelSeries GameSense (SteelSeries GG / Engine helyi felülete)
// Mindegyik ugyanazokat az effekt-kockákat kapja, mint az OpenRGB eszközök.
use super::orgb::Device;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct XDev {
    pub dev: Device,
    pub src: &'static str,
    pub note: String,
}

struct X {
    devs: Mutex<Vec<XDev>>,
    last_enum: Mutex<Option<Instant>>,
    #[cfg(windows)]
    lamps: Mutex<Vec<wdl::Lamp>>,
}
fn x() -> &'static X {
    static S: OnceLock<X> = OnceLock::new();
    S.get_or_init(|| X {
        devs: Mutex::new(vec![]),
        last_enum: Mutex::new(None),
        #[cfg(windows)]
        lamps: Mutex::new(vec![]),
    })
}

fn stub(name: &str, vendor: &str, id: &str, kind: i32, n: usize) -> Device {
    Device { idx: u32::MAX, kind, name: name.into(), vendor: vendor.into(), location: id.into(), colors: vec![0; n.max(1)], ..Default::default() }
}

/// az eszközlista (gyorsítótárból)
pub fn devices() -> Vec<XDev> {
    x().devs.lock().unwrap().clone()
}

/// újrakeresés (blokkol, néhány száz ms)
pub fn refresh() {
    *x().last_enum.lock().unwrap() = Some(Instant::now());
    let mut v = Vec::new();
    #[cfg(windows)]
    {
        let lamps = wdl::enumerate();
        for l in &lamps {
            v.push(XDev {
                dev: stub(&l.name, "Windows Dynamic Lighting", &format!("wdl:{}", l.id), l.kind, l.order.len()),
                src: "wdl",
                note: if l.available { String::new() } else { "a Windows most mást enged vezérelni (Dynamic Lighting)".into() },
            });
        }
        *x().lamps.lock().unwrap() = lamps;
    }
    if razer::available() {
        v.push(XDev { dev: stub("Razer Chroma eszközök", "Razer (Synapse)", "razer:chroma", 5, 22), src: "razer", note: "billentyűzet, egér, egérpad, headset, Chroma Link".into() });
    } else {
        razer::release();
    }
    if ss::address().is_some() {
        v.push(XDev { dev: stub("SteelSeries eszközök", "SteelSeries (GG)", "ss:gamesense", 5, 22), src: "ss", note: "billentyűzet, egér, headset, egérpad".into() });
    }
    *x().devs.lock().unwrap() = v;
}

/// időnként (30 mp) magától is újrakeres, hogy a frissen bedugott eszköz megjelenjen
pub fn refresh_if_stale() -> bool {
    let stale = x().last_enum.lock().unwrap().map(|t| t.elapsed() > Duration::from_secs(30)).unwrap_or(true);
    if stale {
        let before = x().devs.lock().unwrap().len();
        refresh();
        return x().devs.lock().unwrap().len() != before;
    }
    false
}

/// mint a refresh_if_stale, de háttérszálon; ha bővült/szűkült a lista, szól a felületnek
pub fn refresh_if_stale_bg() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BUSY: AtomicBool = AtomicBool::new(false);
    let stale = x().last_enum.lock().unwrap().map(|t| t.elapsed() > Duration::from_secs(30)).unwrap_or(true);
    if !stale || BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        if refresh_if_stale() {
            super::notify();
        }
        BUSY.store(false, Ordering::SeqCst);
    });
}

/// egy effekt-kocka kiküldése (colors: OpenRGB formátum 0x00BBGGRR, balról jobbra)
pub fn push(d: &XDev, colors: &[u32]) {
    match d.src {
        #[cfg(windows)]
        "wdl" => {
            let id = d.dev.location.trim_start_matches("wdl:");
            if let Some(l) = x().lamps.lock().unwrap().iter().find(|l| l.id == id) {
                wdl::set(l, colors);
            }
        }
        "razer" => razer::set(colors),
        "ss" => ss::set(colors),
        _ => {}
    }
}

/// a vezérlés visszaadása (kikapcsolt eszköz, hardveres mód, kilépés)
pub fn release(d: &XDev) {
    match d.src {
        "razer" => razer::release(),
        "ss" => ss::release(),
        _ => {}
    }
}
pub fn shutdown() {
    razer::release();
    ss::release();
}

pub fn status() -> Value {
    json!({
        "wdl": cfg!(windows),
        "wdl_count": devices().iter().filter(|d| d.src == "wdl").count(),
        "razer": razer::available(),
        "steelseries": ss::address().is_some(),
    })
}

fn c3(c: u32) -> (u8, u8, u8) {
    ((c & 0xff) as u8, ((c >> 8) & 0xff) as u8, ((c >> 16) & 0xff) as u8)
}
/// mintavétel a balról jobbra számolt színsorból (0..1)
fn sample(colors: &[u32], t: f32) -> u32 {
    if colors.is_empty() {
        return 0;
    }
    let i = ((t.clamp(0.0, 1.0)) * (colors.len() - 1) as f32).round() as usize;
    colors[i.min(colors.len() - 1)]
}

/* ---------- egyszerű HTTP/1.1 kliens a helyi felületekhez ---------- */
fn http(method: &str, hostport: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
    let hp = hostport.replace("localhost", "127.0.0.1");
    let addr: std::net::SocketAddr = hp.parse().map_err(|_| "hibás cím".to_string())?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(300)).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_millis(1500))).ok();
    s.set_write_timeout(Some(Duration::from_millis(1000))).ok();
    let b = body.unwrap_or("");
    let req = format!("{method} {path} HTTP/1.1\r\nHost: {hp}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    let txt = String::from_utf8_lossy(&buf).to_string();
    let code = txt.split_whitespace().nth(1).and_then(|c| c.parse().ok()).ok_or("nincs válasz")?;
    let (head, mut rest) = txt.split_once("\r\n\r\n").map(|(h, r)| (h.to_lowercase(), r.to_string())).unwrap_or_default();
    if head.contains("transfer-encoding: chunked") {
        let mut out = String::new();
        let mut r = rest.as_str();
        while let Some((len, tail)) = r.split_once("\r\n") {
            let n = usize::from_str_radix(len.trim(), 16).unwrap_or(0);
            if n == 0 || tail.len() < n {
                break;
            }
            out.push_str(&tail[..n]);
            r = tail[n..].trim_start_matches("\r\n");
        }
        rest = out;
    }
    Ok((code, rest))
}

/* ---------- Razer Chroma (Synapse REST) ---------- */
mod razer {
    use super::*;
    struct Sess {
        host: String,
        path: String,
        hb: Instant,
        last: Instant,
    }
    fn st() -> &'static Mutex<Option<Sess>> {
        static S: OnceLock<Mutex<Option<Sess>>> = OnceLock::new();
        S.get_or_init(|| Mutex::new(None))
    }
    pub fn available() -> bool {
        if st().lock().unwrap().is_some() {
            return true;
        }
        matches!(http("GET", "127.0.0.1:54235", "/razer/chromasdk", None), Ok((200, _)))
    }
    fn ensure(g: &mut Option<Sess>) -> bool {
        if g.is_some() {
            return true;
        }
        let body = json!({
            "title": "GlassHub", "description": "GlassLights – minden RGB egy helyen",
            "author": { "name": "Glass", "contact": "https://github.com/BSBlackone/GlassHub" },
            "device_supported": ["keyboard", "mouse", "headset", "mousepad", "keypad", "chromalink"],
            "category": "application"
        });
        let Ok((200, r)) = http("POST", "127.0.0.1:54235", "/razer/chromasdk", Some(&body.to_string())) else { return false };
        let v: Value = serde_json::from_str(&r).unwrap_or_default();
        let Some(uri) = v["uri"].as_str() else { return false };
        let u = uri.trim_start_matches("http://");
        let (host, path) = u.split_once('/').map(|(h, p)| (h.to_string(), format!("/{p}"))).unwrap_or((u.to_string(), "/".into()));
        *g = Some(Sess { host, path, hb: Instant::now(), last: Instant::now() - Duration::from_secs(1) });
        true
    }
    fn bgr(c: u32) -> u32 {
        let (r, g, b) = c3(c);
        (b as u32) << 16 | (g as u32) << 8 | r as u32
    }
    fn grid(colors: &[u32], rows: usize, cols: usize) -> Value {
        Value::Array((0..rows).map(|_| Value::Array((0..cols).map(|c| json!(bgr(sample(colors, c as f32 / (cols.max(2) - 1) as f32)))).collect())).collect())
    }
    fn row(colors: &[u32], n: usize) -> Value {
        Value::Array((0..n).map(|c| json!(bgr(sample(colors, c as f32 / (n.max(2) - 1) as f32)))).collect())
    }
    pub fn set(colors: &[u32]) {
        let mut g = st().lock().unwrap();
        if !ensure(&mut g) {
            return;
        }
        let s = g.as_mut().unwrap();
        // a Chroma REST ~10 kép/mp-et bír kényelmesen
        if s.last.elapsed() < Duration::from_millis(100) {
            return;
        }
        s.last = Instant::now();
        let base = s.path.trim_end_matches('/').to_string();
        let reqs = [
            ("keyboard", json!({ "effect": "CHROMA_CUSTOM", "param": grid(colors, 6, 22) })),
            ("mouse", json!({ "effect": "CHROMA_CUSTOM2", "param": grid(colors, 9, 7) })),
            ("mousepad", json!({ "effect": "CHROMA_CUSTOM", "param": row(colors, 15) })),
            ("headset", json!({ "effect": "CHROMA_CUSTOM", "param": row(colors, 5) })),
            ("keypad", json!({ "effect": "CHROMA_CUSTOM", "param": grid(colors, 4, 5) })),
            ("chromalink", json!({ "effect": "CHROMA_CUSTOM", "param": row(colors, 5) })),
        ];
        let mut ok = false;
        for (dev, body) in reqs {
            if http("PUT", &s.host, &format!("{base}/{dev}"), Some(&body.to_string())).is_ok() {
                ok = true;
            }
        }
        if s.hb.elapsed() > Duration::from_secs(5) {
            s.hb = Instant::now();
            let _ = http("PUT", &s.host, &format!("{base}/heartbeat"), Some(""));
        }
        if !ok {
            // a Synapse újraindult: új munkamenet kell
            *g = None;
        }
    }
    pub fn release() {
        if let Some(s) = st().lock().unwrap().take() {
            let _ = http("DELETE", &s.host, s.path.trim_end_matches('/'), None);
        }
    }
}

/* ---------- SteelSeries GameSense ---------- */
mod ss {
    use super::*;
    const GAME: &str = "GLASSHUB";
    enum H {
        Bitmap,
        Zone(f32),
    }
    struct St {
        addr: String,
        events: Vec<(String, H)>,
        last: Instant,
        n: u32,
    }
    fn st() -> &'static Mutex<Option<St>> {
        static S: OnceLock<Mutex<Option<St>>> = OnceLock::new();
        S.get_or_init(|| Mutex::new(None))
    }
    pub fn address() -> Option<String> {
        #[cfg(windows)]
        let p = std::path::PathBuf::from(std::env::var("PROGRAMDATA").unwrap_or_else(|_| r"C:\ProgramData".into())).join(r"SteelSeries\SteelSeries Engine 3\coreProps.json");
        #[cfg(target_os = "macos")]
        let p = std::path::PathBuf::from("/Library/Application Support/SteelSeries Engine 3/coreProps.json");
        #[cfg(not(any(windows, target_os = "macos")))]
        let p = std::path::PathBuf::from("/nonexistent");
        let v: Value = serde_json::from_slice(&std::fs::read(p).ok()?).ok()?;
        let a = v["address"].as_str()?.to_string();
        // fut-e most a SteelSeries GG
        let sa: std::net::SocketAddr = a.parse().ok()?;
        TcpStream::connect_timeout(&sa, Duration::from_millis(250)).ok()?;
        Some(a)
    }
    fn post(addr: &str, path: &str, body: &Value) -> bool {
        matches!(http("POST", addr, path, Some(&body.to_string())), Ok((200, _)))
    }
    fn ensure(g: &mut Option<St>) -> bool {
        if g.is_some() {
            return true;
        }
        let Some(addr) = address() else { return false };
        if !post(&addr, "/game_metadata", &json!({ "game": GAME, "game_display_name": "GlassHub", "developer": "Glass", "deinitialize_timer_length_ms": 15000 })) {
            return false;
        }
        let mut events = Vec::new();
        // billentyűzetek: billentyűnkénti kép (6×22)
        let ev = "GH_KB".to_string();
        if post(&addr, "/bind_game_event", &json!({ "game": GAME, "event": ev, "value_optional": true, "handlers": [{ "device-type": "rgb-per-key-zones", "mode": "bitmap" }] })) {
            events.push((ev, H::Bitmap));
        }
        // egerek, headsetek, egérpadok: 1–5 zónás eszközök, zónánként a sor egy pontja
        let names = ["one", "two", "three", "four", "five"];
        for n in 1..=5usize {
            for (i, z) in names.iter().take(n).enumerate() {
                let ev = format!("GH_Z{n}_{}", z.to_uppercase());
                let h = json!({ "device-type": format!("rgb-{n}-zone"), "zone": z, "mode": "context-color", "context-frame-key": "c" });
                if post(&addr, "/bind_game_event", &json!({ "game": GAME, "event": ev, "value_optional": true, "handlers": [h] })) {
                    events.push((ev, H::Zone(if n > 1 { i as f32 / (n - 1) as f32 } else { 0.5 })));
                }
            }
        }
        if events.is_empty() {
            return false;
        }
        *g = Some(St { addr, events, last: Instant::now() - Duration::from_secs(1), n: 0 });
        true
    }
    pub fn set(colors: &[u32]) {
        let mut g = st().lock().unwrap();
        if !ensure(&mut g) {
            return;
        }
        let s = g.as_mut().unwrap();
        if s.last.elapsed() < Duration::from_millis(100) {
            return;
        }
        s.last = Instant::now();
        s.n = (s.n + 1) % 100;
        let rgbj = |c: u32| {
            let (r, g, b) = c3(c);
            json!({ "red": r, "green": g, "blue": b })
        };
        let events: Vec<Value> = s
            .events
            .iter()
            .map(|(ev, h)| match h {
                H::Bitmap => {
                    let bm: Vec<Value> = (0..132).map(|i| {
                        let (r, g, b) = c3(sample(colors, (i % 22) as f32 / 21.0));
                        json!([r, g, b])
                    }).collect();
                    json!({ "event": ev, "data": { "value": s.n, "frame": { "bitmap": bm } } })
                }
                H::Zone(t) => json!({ "event": ev, "data": { "value": s.n, "frame": { "c": rgbj(sample(colors, *t)) } } }),
            })
            .collect();
        if !post(&s.addr, "/multiple_game_events", &json!({ "game": GAME, "events": events })) {
            *g = None;
        }
    }
    pub fn release() {
        if let Some(s) = st().lock().unwrap().take() {
            let _ = post(&s.addr, "/stop_game", &json!({ "game": GAME }));
        }
    }
}

/* ---------- Windows Dynamic Lighting (LampArray) ---------- */
#[cfg(windows)]
mod wdl {
    use windows::Devices::Enumeration::DeviceInformation;
    use windows::Devices::Lights::LampArray;
    use windows::UI::Color;

    pub struct Lamp {
        pub id: String,
        pub name: String,
        pub kind: i32,
        pub available: bool,
        pub arr: LampArray,
        /// a lámpák indexei balról jobbra (a fizikai helyzetük szerint)
        pub order: Vec<i32>,
    }

    /// LampArrayKind → OpenRGB eszköztípus
    fn kind(k: i32) -> i32 {
        match k {
            1 => 5,  // Keyboard
            2 => 6,  // Mouse
            3 => 10, // GameController
            5 => 11, // Scene
            7 => 15, // Chassis
            9 | 10 => 11, // Furniture, Art
            11 => 8,      // Headset
            12 => 16,     // Microphone
            13 => 12,     // Speaker
            _ => 17,
        }
    }

    pub fn enumerate() -> Vec<Lamp> {
        let r = (|| -> windows::core::Result<Vec<Lamp>> {
            let sel = LampArray::GetDeviceSelector()?;
            let infos = DeviceInformation::FindAllAsyncAqsFilter(&sel)?.join()?;
            let mut v = Vec::new();
            for info in infos {
                let id = info.Id()?;
                let name = info.Name().map(|n| n.to_string()).unwrap_or_default();
                let Ok(arr) = LampArray::FromIdAsync(&id).and_then(|op| op.join()) else { continue };
                let n = arr.LampCount().unwrap_or(0);
                if n <= 0 {
                    continue;
                }
                let mut xs: Vec<(f32, i32)> = (0..n).map(|i| (arr.GetLampInfo(i).and_then(|li| li.Position()).map(|p| p.X).unwrap_or(i as f32), i)).collect();
                xs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                v.push(Lamp {
                    id: id.to_string(),
                    name: if name.is_empty() { "Dynamic Lighting eszköz".into() } else { name },
                    kind: kind(arr.LampArrayKind().map(|k| k.0).unwrap_or(0)),
                    available: arr.IsAvailable().unwrap_or(true),
                    order: xs.into_iter().map(|x| x.1).collect(),
                    arr,
                });
            }
            Ok(v)
        })();
        r.unwrap_or_else(|e| {
            log::warn!("Dynamic Lighting: {e}");
            vec![]
        })
    }

    pub fn set(l: &Lamp, colors: &[u32]) {
        let n = l.order.len().min(colors.len());
        let cols: Vec<Color> = colors[..n].iter().map(|&c| Color { A: 255, R: (c & 0xff) as u8, G: ((c >> 8) & 0xff) as u8, B: ((c >> 16) & 0xff) as u8 }).collect();
        let _ = l.arr.SetColorsForIndices(&cols, &l.order[..n]);
    }
}
