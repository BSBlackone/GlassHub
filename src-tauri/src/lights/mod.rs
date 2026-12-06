// GlassLights: minden RGB világítás egy helyen. Az eszközöket az OpenRGB (GPL, külön program) kezeli,
// amit a GlassHub első használatkor letölt és háttérszerverként indít; a GlassHub az OpenRGB SDK
// protokollján vezérli az összes eszközt: szoftveres effektek (szivárvány, hullám, lélegzés,
// hőmérséklet szerinti szín…), az eszközök saját hardveres módjai, OpenRGB profilok.
pub mod extra;
pub mod orgb;

use orgb::{rgb, Client, Device};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::Emitter;

const GITLAB_API: &str = "https://gitlab.com/api/v4/projects/CalcProgrammer1%2FOpenRGB/releases?per_page=20";
const FALLBACK_WIN: &str = "https://openrgb.org/releases/release_0.9/OpenRGB_0.9_Windows_64_b5f46e3.zip";
const FALLBACK_MAC_ARM: &str = "https://openrgb.org/releases/release_0.9/OpenRGB_0.9_MacOS_ARM64_b5f46e3.zip";
const FALLBACK_MAC_X64: &str = "https://openrgb.org/releases/release_0.9/OpenRGB_0.9_MacOS_Intel_b5f46e3.zip";
const TASK: &str = "GlassHub OpenRGB";

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct HwMode {
    pub mode: String,
    pub color: String,
    pub speed: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub effect: String,
    pub c1: String,
    pub c2: String,
    pub brightness: u32,
    pub speed: u32,
    pub temp_src: String,
    pub disabled: Vec<String>,
    pub dev_color: HashMap<String, String>,
    pub hw: HashMap<String, HwMode>,
    pub auto_apply: bool,
    pub host: String,
    pub port: u16,
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            effect: "wave".into(),
            c1: "#7c5cff".into(),
            c2: "#22d3ee".into(),
            brightness: 100,
            speed: 5,
            temp_src: "cpu".into(),
            disabled: vec![],
            dev_color: HashMap::new(),
            hw: HashMap::new(),
            auto_apply: true,
            host: "127.0.0.1".into(),
            port: orgb::PORT,
        }
    }
}

/// az eszközlista / beállítások változásszámlálója: az effekt szál csak változáskor másolja le őket
static DEV_GEN: AtomicU64 = AtomicU64::new(0);
static SET_GEN: AtomicU64 = AtomicU64::new(0);
fn set_devices(d: Vec<Device>) {
    *l().devices.lock().unwrap() = d;
    DEV_GEN.fetch_add(1, Ordering::SeqCst);
}

struct L {
    client: Mutex<Option<Client>>,
    devices: Mutex<Vec<Device>>,
    settings: Mutex<Settings>,
    gen: AtomicU64,
    running: AtomicBool,
    child: Mutex<Option<std::process::Child>>,
    error: Mutex<String>,
    gui: AtomicBool,
    latest: Mutex<Option<String>>,
}
fn l() -> &'static L {
    static S: OnceLock<L> = OnceLock::new();
    S.get_or_init(|| L {
        client: Mutex::new(None),
        devices: Mutex::new(vec![]),
        settings: Mutex::new(crate::winutil::load_json(&settings_path())),
        gen: AtomicU64::new(0),
        running: AtomicBool::new(false),
        child: Mutex::new(None),
        error: Mutex::new(String::new()),
        gui: AtomicBool::new(false),
        latest: Mutex::new(None),
    })
}
fn app() -> Option<&'static tauri::AppHandle> {
    APP.get()
}
static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
fn notify() {
    if let Some(a) = app() {
        let _ = a.emit("rgb-changed", ());
    }
}
fn settings_path() -> PathBuf {
    crate::winutil::glass_dir("lights.json")
}
fn key(d: &Device) -> String {
    format!("{}|{}", d.name, d.location)
}

/* ---------- OpenRGB program ---------- */
fn find_exe(root: &std::path::Path) -> Option<PathBuf> {
    let target = if cfg!(windows) { "openrgb.exe" } else { "openrgb" };
    let mut stack = vec![(root.to_path_buf(), 0)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && depth < 5 {
                stack.push((p, depth + 1));
            } else if p.file_name().map(|n| n.to_string_lossy().to_lowercase() == target).unwrap_or(false) {
                return Some(p);
            }
        }
    }
    None
}
/// az OpenRGB helye – gyorsítótárazva (a keresés mappabejárás; a felület állapotlekérése sokszor kéri)
static EXE_CACHE: Mutex<Option<(Instant, Option<PathBuf>)>> = Mutex::new(None);
fn exe_path() -> Option<PathBuf> {
    let mut g = EXE_CACHE.lock().unwrap();
    if let Some((t, p)) = g.as_ref() {
        if t.elapsed() < Duration::from_secs(30) && p.as_ref().map(|p| p.exists()).unwrap_or(true) {
            return p.clone();
        }
    }
    let p = find_exe_now();
    *g = Some((Instant::now(), p.clone()));
    p
}
fn forget_exe() {
    *EXE_CACHE.lock().unwrap() = None;
}
fn find_exe_now() -> Option<PathBuf> {
    if let Some(p) = find_exe(&crate::winutil::tools_dir().join("OpenRGB")) {
        return Some(p);
    }
    let sys: &[&str] = if cfg!(windows) { &[r"C:\Program Files\OpenRGB\OpenRGB.exe", r"C:\Program Files (x86)\OpenRGB\OpenRGB.exe"] } else { &["/Applications/OpenRGB.app/Contents/MacOS/OpenRGB"] };
    sys.iter().map(PathBuf::from).find(|p| p.exists())
}

fn connect() -> Result<(), String> {
    let (host, port) = {
        let s = l().settings.lock().unwrap();
        (if s.host.is_empty() { "127.0.0.1".to_string() } else { s.host.clone() }, if s.port == 0 { orgb::PORT } else { s.port })
    };
    let mut c = Client::connect(&host, port)?;
    let devs = c.devices()?;
    set_devices(devs);
    *l().client.lock().unwrap() = Some(c);
    l().error.lock().unwrap().clear();
    watch_devices();
    Ok(())
}

/// kapcsolódás után az OpenRGB még 10–40 mp-ig keresi az eszközöket (SMBus, USB, hálózat):
/// addig 3 mp-enként újraolvassuk a listát, és szólunk a felületnek, ha bővült
fn watch_devices() {
    static GEN: AtomicU64 = AtomicU64::new(0);
    let g = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        let t = Instant::now();
        let mut last = usize::MAX;
        let mut stable = Instant::now();
        while GEN.load(Ordering::SeqCst) == g && t.elapsed() < Duration::from_secs(90) {
            std::thread::sleep(Duration::from_secs(3));
            if reload_devices().is_err() {
                return;
            }
            let n = l().devices.lock().unwrap().len();
            if n != last {
                last = n;
                stable = Instant::now();
                notify();
            } else if stable.elapsed() > Duration::from_secs(20) && t.elapsed() > Duration::from_secs(30) {
                return;
            }
        }
    });
}
fn connected() -> bool {
    l().client.lock().unwrap().is_some()
}
fn reload_devices() -> Result<(), String> {
    let mut g = l().client.lock().unwrap();
    let c = g.as_mut().ok_or("nincs kapcsolat")?;
    match c.devices() {
        Ok(d) => {
            set_devices(d);
            Ok(())
        }
        Err(e) => {
            *g = None;
            Err(e)
        }
    }
}

fn start_server(admin: bool) -> Result<(), String> {
    if Client::connect("127.0.0.1", orgb::PORT).is_ok() {
        return Ok(());
    }
    let exe = exe_path().ok_or("az OpenRGB még nincs telepítve")?;
    let gui = l().gui.load(Ordering::SeqCst);
    let args = format!("--server --server-port {}{}", orgb::PORT, if gui { " --gui --startminimized" } else { "" });
    if admin && !crate::winutil::is_elevated() {
        #[cfg(windows)]
        {
            // ha van ütemezett feladat (rendszergazdai indítás UAC nélkül), azt használjuk
            let ok = crate::winutil::hidden(std::process::Command::new("schtasks.exe").args(["/Run", "/TN", TASK])).output().map(|o| o.status.success()).unwrap_or(false);
            if !ok {
                crate::winutil::run_elevated(&exe.display().to_string(), &args, false)?;
            }
        }
        #[cfg(not(windows))]
        return Err("csak Windowson".into());
    } else {
        let mut c = std::process::Command::new(&exe);
        c.args(["--server", "--server-port", &orgb::PORT.to_string()]);
        if gui {
            c.args(["--gui", "--startminimized"]);
        }
        if let Some(d) = exe.parent() {
            c.current_dir(d);
        }
        let ch = crate::winutil::hidden(&mut c).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map_err(|e| format!("az OpenRGB nem indítható: {e}"))?;
        *l().child.lock().unwrap() = Some(ch);
    }
    Ok(())
}

/// a futó OpenRGB leállítása (frissítés, újraindítás előtt); a rendszergazdaként futót UAC-cal
fn kill_server() {
    *l().client.lock().unwrap() = None;
    if let Some(mut c) = l().child.lock().unwrap().take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    if Client::connect("127.0.0.1", orgb::PORT).is_err() {
        return;
    }
    #[cfg(windows)]
    {
        let _ = crate::winutil::hidden(std::process::Command::new("taskkill.exe").args(["/F", "/IM", "OpenRGB.exe"])).output();
        std::thread::sleep(Duration::from_millis(600));
        if Client::connect("127.0.0.1", orgb::PORT).is_ok() {
            let _ = crate::winutil::run_elevated("taskkill.exe", "/F /IM OpenRGB.exe", true);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("pkill").args(["-x", "OpenRGB"]).output();
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(5) && Client::connect("127.0.0.1", orgb::PORT).is_ok() {
        std::thread::sleep(Duration::from_millis(300));
    }
}

fn version_file() -> PathBuf {
    crate::winutil::tools_dir().join("OpenRGB").join("glasshub-version.txt")
}
/// a telepített OpenRGB verziója (a GlassHub által letöltöttnél ismert)
fn installed_version() -> Option<String> {
    std::fs::read_to_string(version_file()).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}
fn ver_num(tag: &str) -> Vec<u32> {
    tag.trim_start_matches("release_candidate_").trim_start_matches("release_").trim_start_matches('v').split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).collect()
}

/* ---------- effektek ---------- */
fn hex(s: &str) -> (f32, f32, f32) {
    let h = s.trim_start_matches('#');
    let p = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f32;
    if h.len() >= 6 {
        (p(0), p(2), p(4))
    } else {
        (255.0, 255.0, 255.0)
    }
}
fn hsv(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let (r, g, b) = match h as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    ((r + m) * 255.0, (g + m) * 255.0, (b + m) * 255.0)
}
fn lerp(a: (f32, f32, f32), b: (f32, f32, f32), t: f32) -> (f32, f32, f32) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
}
pub fn animated(effect: &str) -> bool {
    !matches!(effect, "static" | "gradient" | "off" | "hardware")
}

fn temp_color(src: &str) -> (f32, f32, f32) {
    let s = crate::status::snapshot(false);
    let usage = |v: &Value| (v.as_f64().unwrap_or(0.0), 0.0, 100.0);
    let (val, lo, hi) = match src {
        "gpu" => s["gpus"][0]["temp"].as_f64().map(|t| (t, 35.0, 85.0)).unwrap_or_else(|| usage(&s["gpus"][0]["usage"])),
        "load" => usage(&s["cpu"]["usage"]),
        _ => s["cpu"]["temp"].as_f64().map(|t| (t, 35.0, 90.0)).unwrap_or_else(|| usage(&s["cpu"]["usage"])),
    };
    let t = ((val - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
    // hideg: türkiz → meleg: lila → forró: piros
    hsv(190.0 - 190.0 * t, 1.0, 1.0)
}

fn frame(d: &Device, s: &Settings, t: f32, temp: (f32, f32, f32)) -> Vec<u32> {
    let n = d.colors.len().max(d.leds.len()).max(1);
    let c1 = s.dev_color.get(&key(d)).map(|c| hex(c)).unwrap_or_else(|| hex(&s.c1));
    let c2 = hex(&s.c2);
    let sp = s.speed.clamp(1, 10) as f32;
    let br = s.brightness.min(100) as f32 / 100.0;
    let out = (0..n).map(|i| {
        let x = if n > 1 { i as f32 / (n - 1) as f32 } else { 0.0 };
        let c = match s.effect.as_str() {
            "off" => (0.0, 0.0, 0.0),
            "static" => c1,
            "gradient" => lerp(c1, c2, x),
            "rainbow" => hsv(t * sp * 18.0, 1.0, 1.0),
            "wave" => hsv(x * 300.0 - t * sp * 40.0, 1.0, 1.0),
            "aurora" => {
                let k = 0.5 + 0.5 * (x * 6.283 * 1.2 - t * sp * 0.6).sin();
                lerp(c1, c2, k)
            }
            "breath" => {
                let k = 0.5 - 0.5 * (t * sp * 0.7).cos();
                lerp((0.0, 0.0, 0.0), c1, k * k)
            }
            "cycle" => lerp(c1, c2, 0.5 - 0.5 * (t * sp * 0.5).cos()),
            "chase" => {
                let pos = (t * sp * 0.25).fract();
                let dist = ((x - pos).rem_euclid(1.0)).min(1.0);
                let k = (1.0 - dist * 4.0).max(0.0);
                lerp(lerp((0.0, 0.0, 0.0), c2, 0.15), c1, k)
            }
            "temp" => temp,
            _ => c1,
        };
        rgb((c.0 * br).clamp(0.0, 255.0) as u8, (c.1 * br).clamp(0.0, 255.0) as u8, (c.2 * br).clamp(0.0, 255.0) as u8)
    });
    out.collect()
}

/// az effekt futtatása: animált effektnél 30 kép/mp, statikusnál egyszer (és 10 mp-enként frissítve).
/// Az OpenRGB eszközök mellett a Windows Dynamic Lighting, Razer Chroma és SteelSeries eszközöket is hajtja.
fn run_effect() {
    let gen = l().gen.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        l().running.store(true, Ordering::SeqCst);
        let t0 = Instant::now();
        let mut custom_done: Vec<String> = Vec::new();
        let mut x_active: Vec<String> = Vec::new();
        let mut last_static = Instant::now() - Duration::from_secs(60);
        let mut temp = (0.0, 0.0, 0.0);
        let mut last_temp = Instant::now() - Duration::from_secs(10);
        let mut last_poll = Instant::now();
        let (mut s, mut s_gen) = (l().settings.lock().unwrap().clone(), SET_GEN.load(Ordering::SeqCst));
        let (mut devs, mut d_gen) = (l().devices.lock().unwrap().clone(), DEV_GEN.load(Ordering::SeqCst));
        while l().gen.load(Ordering::SeqCst) == gen {
            // 30 kép/mp mellett ne másoljuk le minden képkockánál a beállításokat és az eszközlistát
            let sg = SET_GEN.load(Ordering::SeqCst);
            if sg != s_gen {
                s = l().settings.lock().unwrap().clone();
                s_gen = sg;
            }
            let anim = animated(&s.effect);
            // eszközlista változás (OpenRGB jelzés, újonnan bedugott eszköz)
            if last_poll.elapsed() > Duration::from_secs(2) {
                last_poll = Instant::now();
                let mut changed = false;
                if let Some(c) = l().client.lock().unwrap().as_mut() {
                    if c.poll_changed() {
                        if let Ok(d) = c.devices() {
                            set_devices(d);
                            custom_done.clear();
                            changed = true;
                        }
                    }
                }
                // a Dynamic Lighting / Razer / SteelSeries újrakeresése külön szálon fut (ne akadjon meg az animáció)
                extra::refresh_if_stale_bg();
                if changed {
                    last_static = Instant::now() - Duration::from_secs(60);
                    notify();
                }
            }
            if !anim && last_static.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            if s.effect == "temp" && last_temp.elapsed() > Duration::from_millis(1000) {
                temp = temp_color(&s.temp_src);
                last_temp = Instant::now();
            }
            let dg = DEV_GEN.load(Ordering::SeqCst);
            if dg != d_gen {
                devs = l().devices.lock().unwrap().clone();
                d_gen = dg;
            }
            let t = t0.elapsed().as_secs_f32();
            {
                let mut g = l().client.lock().unwrap();
                if let Some(c) = g.as_mut() {
                    let mut failed = false;
                    for d in &devs {
                        let k = key(d);
                        if s.disabled.contains(&k) || s.hw.contains_key(&k) || s.effect == "hardware" {
                            continue;
                        }
                        if !custom_done.contains(&k) {
                            // szoftveres vezérlés: az eszköz "Direct" (egyedi) módba kerül
                            let _ = c.set_custom_mode(d.idx);
                            custom_done.push(k.clone());
                        }
                        if c.update_leds(d.idx, &frame(d, &s, t, temp)).is_err() {
                            failed = true;
                            break;
                        }
                    }
                    if failed {
                        *g = None;
                        *l().error.lock().unwrap() = "megszakadt a kapcsolat az OpenRGB-vel".into();
                        notify();
                    }
                }
            }
            // a többi felület (Windows Dynamic Lighting, Razer, SteelSeries)
            for xd in extra::devices() {
                let k = key(&xd.dev);
                if s.disabled.contains(&k) || s.effect == "hardware" {
                    if let Some(p) = x_active.iter().position(|a| a == &k) {
                        x_active.remove(p);
                        extra::release(&xd);
                    }
                    continue;
                }
                if !x_active.contains(&k) {
                    x_active.push(k);
                }
                extra::push(&xd, &frame(&xd.dev, &s, t, temp));
            }
            last_static = Instant::now();
            std::thread::sleep(Duration::from_millis(if anim { 33 } else { 100 }));
        }
        if l().gen.load(Ordering::SeqCst) == gen {
            l().running.store(false, Ordering::SeqCst);
        }
    });
}

fn apply_hw(k: &str, hm: &HwMode, save: bool) -> Result<(), String> {
    let devs = l().devices.lock().unwrap().clone();
    let d = devs.iter().find(|d| key(d) == k).ok_or("az eszköz nem található")?;
    let idx = d.modes.iter().position(|m| m.name == hm.mode).ok_or("ismeretlen mód")?;
    let mut m = d.modes[idx].clone();
    let (r, g, b) = hex(&hm.color);
    if m.color_mode == orgb::COLOR_MODE_SPECIFIC || !m.colors.is_empty() {
        let n = m.colors.len().max(m.colors_min as usize).max(1);
        m.colors = vec![rgb(r as u8, g as u8, b as u8); n];
        m.color_mode = orgb::COLOR_MODE_SPECIFIC;
    }
    if let Some(sp) = hm.speed {
        if m.flags & orgb::MODE_HAS_SPEED != 0 {
            let (lo, hi) = (m.speed_min.min(m.speed_max), m.speed_min.max(m.speed_max));
            m.speed = if m.speed_min <= m.speed_max { lo + (hi - lo) * sp.min(10) / 10 } else { hi - (hi - lo) * sp.min(10) / 10 };
        }
    }
    let mut guard = l().client.lock().unwrap();
    let c = guard.as_mut().ok_or("nincs kapcsolat")?;
    c.update_mode(d.idx, idx as i32, &m, save)?;
    // a statikus/egyedi színű módoknál a LED-ek színét is beállítjuk
    if m.color_mode == orgb::COLOR_MODE_PER_LED {
        let n = d.colors.len().max(1);
        let _ = c.update_leds(d.idx, &vec![rgb(r as u8, g as u8, b as u8); n]);
    }
    Ok(())
}

fn save_settings() {
    SET_GEN.fetch_add(1, Ordering::SeqCst);
    let s = l().settings.lock().unwrap().clone();
    let _ = crate::winutil::save_json(&settings_path(), &s);
}

/// GlassHub indulásakor: ha be van kapcsolva, kapcsolódás és az utolsó effekt alkalmazása
pub fn setup(app: &tauri::App) {
    let _ = APP.set(app.handle().clone());
    if !l().settings.lock().unwrap().auto_apply {
        return;
    }
    std::thread::spawn(|| {
        // a nem OpenRGB-s eszközök (Dynamic Lighting, Razer, SteelSeries) azonnal indulhatnak
        extra::refresh();
        if !extra::devices().is_empty() {
            run_effect();
        }
        // a szerver lehet, hogy most indul (ütemezett feladat) – 90 mp-ig próbálkozunk
        let start = Instant::now();
        let mut tried_start = false;
        while start.elapsed() < Duration::from_secs(90) {
            if connect().is_ok() {
                // az OpenRGB induláskor még keresi az eszközöket
                std::thread::sleep(Duration::from_secs(2));
                let _ = reload_devices();
                let hw = l().settings.lock().unwrap().hw.clone();
                for (k, m) in hw {
                    let _ = apply_hw(&k, &m, false);
                }
                run_effect();
                return;
            }
            if !tried_start && start.elapsed() > Duration::from_secs(15) && exe_path().is_some() && !task_exists() {
                tried_start = true;
                let _ = start_server(false);
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    });
}
pub fn shutdown() {
    l().gen.fetch_add(1, Ordering::SeqCst);
    extra::shutdown();
    if let Some(mut c) = l().child.lock().unwrap().take() {
        let _ = c.kill();
    }
}

/// van-e ütemezett feladat (schtasks.exe indítása ~100–300 ms: az eredményt 60 mp-ig megjegyezzük)
static TASK_CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
fn task_exists() -> bool {
    if let Some((t, v)) = *TASK_CACHE.lock().unwrap() {
        if t.elapsed() < Duration::from_secs(60) {
            return v;
        }
    }
    #[cfg(windows)]
    let v = crate::winutil::hidden(std::process::Command::new("schtasks.exe").args(["/Query", "/TN", TASK])).output().map(|o| o.status.success()).unwrap_or(false);
    #[cfg(not(windows))]
    let v = false;
    *TASK_CACHE.lock().unwrap() = Some((Instant::now(), v));
    v
}
fn forget_task() {
    *TASK_CACHE.lock().unwrap() = None;
}

/* ---------- parancsok ---------- */
fn state_json() -> Value {
    let exe = exe_path();
    let devs = l().devices.lock().unwrap().clone();
    let s = l().settings.lock().unwrap().clone();
    let server_proto = l().client.lock().unwrap().as_ref().map(|c| c.server_proto);
    let mut list: Vec<Value> = devs.iter().map(|d| json!({
        "key": key(d), "idx": d.idx, "name": d.name, "vendor": d.vendor, "kind": orgb::kind_name(d.kind), "desc": d.desc, "location": d.location,
        "leds": d.colors.len(), "zones": d.zones, "active_mode": d.active_mode, "src": "openrgb", "note": "",
        "modes": d.modes.iter().map(|m| json!({ "name": m.name, "colors": m.colors_max > 0 || !m.colors.is_empty() || m.color_mode == orgb::COLOR_MODE_PER_LED, "speed": m.flags & orgb::MODE_HAS_SPEED != 0 })).collect::<Vec<_>>(),
        "direct": d.direct_mode().is_some(),
    })).collect();
    for x in extra::devices() {
        let d = &x.dev;
        list.push(json!({
            "key": key(d), "idx": -1, "name": d.name, "vendor": d.vendor, "kind": orgb::kind_name(d.kind), "desc": "", "location": d.location,
            "leds": d.colors.len(), "zones": [], "active_mode": -1, "src": x.src, "note": x.note, "modes": [], "direct": true,
        }));
    }
    json!({
        "server_proto": server_proto,
        "version": installed_version(),
        "latest": *l().latest.lock().unwrap(),
        "gui": l().gui.load(Ordering::SeqCst),
        "installed": exe.is_some(),
        "exe": exe.map(|p| p.display().to_string()),
        "connected": connected(),
        "running": l().running.load(Ordering::SeqCst),
        "error": *l().error.lock().unwrap(),
        "task": task_exists(),
        "elevated": crate::winutil::is_elevated(),
        "platform": std::env::consts::OS,
        "settings": s,
        "devices": list,
    })
}

// aszinkron: a fő szálat (ablak, felület) nem tartja fel a lemez/folyamat lekérdezés
#[tauri::command]
pub async fn rgb_state() -> Value {
    tauri::async_runtime::spawn_blocking(state_json).await.unwrap_or(Value::Null)
}

#[tauri::command]
pub async fn rgb_connect() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| {
        connect()?;
        run_effect();
        Ok(state_json())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn rgb_refresh() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| {
        extra::refresh();
        let r = if !connected() {
            connect()
        } else {
            if let Some(c) = l().client.lock().unwrap().as_mut() {
                let _ = c.rescan();
            }
            std::thread::sleep(Duration::from_millis(1500));
            reload_devices()
        };
        if connected() || !extra::devices().is_empty() {
            run_effect();
        }
        if r.is_err() && extra::devices().is_empty() {
            r?;
        }
        Ok(state_json())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn rgb_start(admin: bool) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        start_server(admin)?;
        // az OpenRGB elindul és megkeresi az eszközöket (ez néhány másodperc)
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(40) {
            std::thread::sleep(Duration::from_millis(800));
            if connect().is_ok() {
                std::thread::sleep(Duration::from_secs(3));
                let _ = reload_devices();
                extra::refresh();
                run_effect();
                return Ok(state_json());
            }
        }
        Err("az OpenRGB szerver nem indult el (40 mp)".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// a legújabb stabil OpenRGB letöltési címe és verziója: Codeberg kiadás → GitLab CI build → 0.9
async fn latest_openrgb() -> (String, String) {
    let mac = cfg!(target_os = "macos");
    let arm = cfg!(target_arch = "aarch64");
    let want = if !mac { "Windows_64" } else if arm { "MacOS_ARM64" } else { "MacOS_Intel" };
    let job = if !mac { "Windows 64" } else if arm { "MacOS ARM64" } else { "MacOS Intel" };
    let stable = |tag: &str| tag.starts_with("release_") && !tag.contains("candidate") && !tag.contains("rc");
    // 1) Codeberg (az OpenRGB új otthona): csatolt zip vagy a leírásban szereplő link
    if let Ok(v) = crate::winutil::get_json("https://codeberg.org/api/v1/repos/OpenRGB/OpenRGB/releases?limit=15").await {
        for rel in v.as_array().cloned().unwrap_or_default() {
            let tag = rel["tag_name"].as_str().unwrap_or("").to_string();
            if rel["prerelease"].as_bool().unwrap_or(false) || rel["draft"].as_bool().unwrap_or(false) || !stable(&tag) {
                continue;
            }
            for a in rel["assets"].as_array().cloned().unwrap_or_default() {
                let n = a["name"].as_str().unwrap_or("");
                if n.contains(want) && n.ends_with(".zip") && !n.contains("Qt5") {
                    if let Some(u) = a["browser_download_url"].as_str() {
                        return (u.to_string(), tag);
                    }
                }
            }
            let body = rel["body"].as_str().unwrap_or("");
            if let Some(u) = body.split(|c: char| c.is_whitespace() || "()[]<>\"'".contains(c)).find(|w| w.starts_with("https://") && w.contains(want) && w.ends_with(".zip") && !w.contains("Qt5")) {
                return (u.to_string(), tag);
            }
            break;
        }
    }
    // 2) GitLab tükör: a kiadás CI buildje
    if let Ok(v) = crate::winutil::get_json(GITLAB_API).await {
        let mut tags: Vec<String> = v.as_array().cloned().unwrap_or_default().iter().filter_map(|r| r["tag_name"].as_str().map(String::from)).filter(|t| stable(t)).collect();
        tags.sort_by(|a, b| ver_num(b).cmp(&ver_num(a)));
        if let Some(tag) = tags.first() {
            let url = format!("https://gitlab.com/CalcProgrammer1/OpenRGB/-/jobs/artifacts/{}/download?job={}", tag, job.replace(' ', "%20"));
            return (url, tag.clone());
        }
    }
    ((if !mac { FALLBACK_WIN } else if arm { FALLBACK_MAC_ARM } else { FALLBACK_MAC_X64 }).to_string(), "release_0.9".into())
}

#[tauri::command]
pub async fn rgb_install(app: tauri::AppHandle) -> Result<Value, String> {
    let (url, tag) = latest_openrgb().await;
    let dir = crate::winutil::tools_dir().join("OpenRGB");
    let zip = crate::winutil::tools_dir().join("openrgb.zip");
    crate::winutil::download(&app, "rgb-dl", &url, &zip).await?;
    let was_running = Client::connect("127.0.0.1", orgb::PORT).is_ok();
    let d2 = dir.clone();
    let z2 = zip.clone();
    let t2 = tag.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        // frissítésnél a régi motor leáll, különben a fájljai zárolva vannak
        l().gen.fetch_add(1, Ordering::SeqCst);
        kill_server();
        let f = std::fs::File::open(&z2).map_err(|e| e.to_string())?;
        let mut a = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(&d2);
        std::fs::create_dir_all(&d2).map_err(|e| e.to_string())?;
        a.extract(&d2).map_err(|e| format!("kicsomagolási hiba: {e}"))?;
        // a GitLab build egy belső zipet tartalmazhat
        if find_exe(&d2).is_none() {
            for e in std::fs::read_dir(&d2).map_err(|e| e.to_string())?.flatten() {
                let p = e.path();
                if p.extension().map(|x| x == "zip").unwrap_or(false) {
                    if let Ok(f) = std::fs::File::open(&p) {
                        if let Ok(mut a) = zip::ZipArchive::new(f) {
                            let _ = a.extract(&d2);
                        }
                    }
                }
            }
        }
        #[cfg(unix)]
        if let Some(p) = find_exe(&d2) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::write(version_file(), &t2);
        let _ = std::fs::remove_file(&z2);
        forget_exe();
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;
    if exe_path().is_none() {
        return Err("a letöltött csomagban nincs OpenRGB program".into());
    }
    *l().latest.lock().unwrap() = Some(tag);
    if was_running {
        // frissítés után újraindítjuk ugyanúgy (az ütemezett feladat rendszergazdaként indítja)
        let admin = task_exists();
        tauri::async_runtime::spawn_blocking(move || {
            let _ = start_server(admin);
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(800));
                if connect().is_ok() {
                    run_effect();
                    break;
                }
            }
        })
        .await
        .ok();
    }
    Ok(state_json())
}

/* ---------- hibakeresés: miért nem látszik egy eszköz ---------- */
// gyártói RGB programok, amelyek lefoglalják az eszközöket (az OpenRGB ilyenkor nem éri el őket)
const CONFLICTS: &[(&str, &str, bool)] = &[
    ("icue", "Corsair iCUE", false),
    ("lightingservice", "ASUS Aura (LightingService)", false),
    ("armourycrate", "ASUS Armoury Crate", false),
    ("aurawallpaper", "ASUS Aura Wallpaper", false),
    ("mysticlight", "MSI Mystic Light", false),
    ("ledkeeper", "MSI Mystic Light (LEDKeeper)", false),
    ("msi center", "MSI Center", false),
    ("rgbfusion", "Gigabyte RGB Fusion", false),
    ("gigabyte control center", "Gigabyte Control Center", false),
    ("gcc.exe", "Gigabyte Control Center", false),
    ("nzxt cam", "NZXT CAM", false),
    ("signalrgb", "SignalRGB", false),
    ("lghub", "Logitech G HUB", false),
    ("ngenuity", "HyperX NGENUITY", false),
    ("masterplus", "Cooler Master MasterPlus", false),
    ("tt rgb plus", "Thermaltake TT RGB Plus", false),
    ("l-connect", "Lian Li L-Connect", false),
    ("polychrome", "ASRock Polychrome", false),
    ("fury ctrl", "Kingston FURY CTRL", false),
    ("razer synapse", "Razer Synapse", true),
    ("razercentral", "Razer Synapse", true),
    ("steelseriesgg", "SteelSeries GG", true),
    ("steelseriesengine", "SteelSeries Engine", true),
];

fn conflicts() -> Vec<Value> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let mut out: Vec<Value> = Vec::new();
    for p in sys.processes().values() {
        let n = p.name().to_string_lossy().to_lowercase();
        if let Some((pat, label, sdk)) = CONFLICTS.iter().find(|(pat, _, _)| n.contains(pat)) {
            if !out.iter().any(|o| o["label"] == *label) {
                out.push(json!({ "pattern": pat, "label": label, "sdk": sdk, "process": p.name().to_string_lossy() }));
            }
        }
    }
    out
}

fn pawnio_installed() -> bool {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SYSTEM\CurrentControlSet\Services\PawnIO").is_ok()
    }
    #[cfg(not(windows))]
    true
}

/// fut-e rendszergazdaként az OpenRGB (ha nem tudjuk megnyitni a tokenjét, az emelt jogú folyamat)
fn server_elevated() -> Option<bool> {
    #[cfg(windows)]
    unsafe {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
        use windows_sys::Win32::System::Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
        let mut sys = System::new();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        let pid = sys.processes().values().find(|p| p.name().to_string_lossy().eq_ignore_ascii_case("openrgb.exe"))?.pid().as_u32();
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return Some(true);
        }
        let mut tok = std::ptr::null_mut();
        let r = if OpenProcessToken(h, TOKEN_QUERY, &mut tok) == 0 {
            Some(true)
        } else {
            let mut e: TOKEN_ELEVATION = std::mem::zeroed();
            let mut len = 0u32;
            let ok = GetTokenInformation(tok, TokenElevation, &mut e as *mut _ as *mut _, std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut len);
            CloseHandle(tok);
            if ok == 0 { None } else { Some(e.TokenIsElevated != 0) }
        };
        CloseHandle(h);
        r
    }
    #[cfg(not(windows))]
    None
}

#[tauri::command]
pub async fn rgb_diag() -> Result<Value, String> {
    if l().latest.lock().unwrap().is_none() {
        if let Ok(v) = crate::winutil::get_json(GITLAB_API).await {
            let mut tags: Vec<String> = v.as_array().cloned().unwrap_or_default().iter().filter_map(|r| r["tag_name"].as_str().map(String::from)).filter(|t| t.starts_with("release_") && !t.contains("candidate")).collect();
            tags.sort_by(|a, b| ver_num(b).cmp(&ver_num(a)));
            *l().latest.lock().unwrap() = tags.first().cloned();
        }
    }
    tauri::async_runtime::spawn_blocking(|| {
        let installed = installed_version();
        let latest = l().latest.lock().unwrap().clone();
        let outdated = match (&installed, &latest) {
            (Some(i), Some(lt)) => ver_num(i) < ver_num(lt),
            (None, _) => exe_path().map(|p| p.starts_with(crate::winutil::tools_dir())).unwrap_or(false),
            _ => false,
        };
        let server_proto = l().client.lock().unwrap().as_ref().map(|c| c.server_proto);
        json!({
            "installed": installed,
            "latest": latest,
            "outdated": outdated || server_proto.map(|p| p > 0 && p < 5).unwrap_or(false),
            "server_proto": server_proto,
            "server_elevated": server_elevated(),
            "pawnio": pawnio_installed(),
            "conflicts": conflicts(),
            "extra": extra::status(),
            "platform": std::env::consts::OS,
        })
    })
    .await
    .map_err(|e| e.to_string())
}

/// PawnIO: az OpenRGB 1.x ezzel a meghajtóval éri el az SMBus-t (memória, alaplap világítás)
#[tauri::command]
pub async fn rgb_pawnio(app: tauri::AppHandle) -> Result<Value, String> {
    #[cfg(windows)]
    {
        let exe = crate::winutil::tools_dir().join("PawnIO_setup.exe");
        crate::winutil::download(&app, "rgb-dl", "https://github.com/namazso/PawnIO.Setup/releases/latest/download/PawnIO_setup.exe", &exe).await?;
        let p = exe.display().to_string();
        tauri::async_runtime::spawn_blocking(move || crate::winutil::run_elevated(&p, "", true)).await.map_err(|e| e.to_string())??;
        if !pawnio_installed() {
            return Err("a PawnIO telepítése nem fejeződött be".into());
        }
        Ok(state_json())
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Err("csak Windowson".into())
    }
}

/// egy ütköző gyártói program bezárása (ha szolgáltatás, rendszergazdai joggal)
#[tauri::command]
pub async fn rgb_close_app(pattern: String) -> Result<(), String> {
    if !CONFLICTS.iter().any(|(p, _, _)| *p == pattern) {
        return Err("ismeretlen program".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
        let mut sys = System::new();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        let mut names: Vec<String> = Vec::new();
        let mut failed = false;
        for p in sys.processes().values() {
            let n = p.name().to_string_lossy().to_string();
            if n.to_lowercase().contains(&pattern) {
                if !p.kill() {
                    failed = true;
                }
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
        if failed {
            #[cfg(windows)]
            {
                let mut script = String::new();
                if pattern == "lightingservice" {
                    script.push_str("Stop-Service -Name LightingService -Force -ErrorAction SilentlyContinue; ");
                }
                for n in &names {
                    script.push_str(&format!("Stop-Process -Name {} -Force -ErrorAction SilentlyContinue; ", crate::winutil::ps_quote(n.trim_end_matches(".exe"))));
                }
                script.push_str("exit 0");
                crate::winutil::powershell_admin(&script, true)?;
            }
            #[cfg(not(windows))]
            return Err("nem sikerült bezárni".to_string());
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// teljes újrakeresés: az RGB motor újraindítása (gui: az OpenRGB saját ablaka is elérhető a tálcán)
#[tauri::command]
pub async fn rgb_restart(admin: bool, gui: Option<bool>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(g) = gui {
            l().gui.store(g, Ordering::SeqCst);
        }
        l().gen.fetch_add(1, Ordering::SeqCst);
        kill_server();
        start_server(admin)?;
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(40) {
            std::thread::sleep(Duration::from_millis(800));
            if connect().is_ok() {
                extra::refresh();
                run_effect();
                return Ok(state_json());
            }
        }
        Err("az OpenRGB szerver nem indult el (40 mp)".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn rgb_set(app: tauri::AppHandle, settings: Settings) -> Result<(), String> {
    let restart = {
        let mut s = l().settings.lock().unwrap();
        let r = s.effect != settings.effect || s.disabled != settings.disabled;
        *s = settings;
        r
    };
    SET_GEN.fetch_add(1, Ordering::SeqCst);
    save_settings();
    if (connected() || !extra::devices().is_empty()) && (restart || !l().running.load(Ordering::SeqCst)) {
        run_effect();
    }
    let _ = app.emit("rgb-changed", ());
    Ok(())
}

/// egy eszköz saját (hardveres) módja; save: az eszköz memóriájába is (GlassHub nélkül is megmarad)
#[tauri::command]
pub async fn rgb_hw(key: String, mode: Option<HwMode>, save: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        match mode {
            Some(m) => {
                apply_hw(&key, &m, save)?;
                l().settings.lock().unwrap().hw.insert(key, m);
            }
            None => {
                l().settings.lock().unwrap().hw.remove(&key);
            }
        }
        save_settings();
        run_effect();
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn rgb_profiles() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut g = l().client.lock().unwrap();
        g.as_mut().ok_or("nincs kapcsolat".to_string())?.profiles()
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn rgb_load_profile(name: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        // a profil a hardveres módokat állítja: a szoftveres effekt megáll
        l().gen.fetch_add(1, Ordering::SeqCst);
        l().running.store(false, Ordering::SeqCst);
        {
            let mut s = l().settings.lock().unwrap();
            s.effect = "hardware".into();
        }
        save_settings();
        let mut g = l().client.lock().unwrap();
        g.as_mut().ok_or("nincs kapcsolat".to_string())?.load_profile(&name)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// OpenRGB indítása rendszergazdaként minden bejelentkezéskor (ütemezett feladat, egyszeri UAC)
#[tauri::command]
pub async fn rgb_autostart(on: bool) -> Result<Value, String> {
    #[cfg(windows)]
    {
        let exe = exe_path().ok_or("az OpenRGB még nincs telepítve")?;
        let script = if on {
            format!(
                "$a = New-ScheduledTaskAction -Execute {} -Argument '--server --server-port {}'; $t = New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME; $p = New-ScheduledTaskPrincipal -UserId $env:USERNAME -RunLevel Highest -LogonType Interactive; $s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit 0; Register-ScheduledTask -TaskName {} -Action $a -Trigger $t -Principal $p -Settings $s -Force | Out-Null; exit 0",
                crate::winutil::ps_quote(&exe.display().to_string()),
                orgb::PORT,
                crate::winutil::ps_quote(TASK)
            )
        } else {
            format!("Unregister-ScheduledTask -TaskName {} -Confirm:$false -ErrorAction SilentlyContinue; exit 0", crate::winutil::ps_quote(TASK))
        };
        let code = tauri::async_runtime::spawn_blocking(move || crate::winutil::powershell_admin(&script, true)).await.map_err(|e| e.to_string())??;
        forget_task();
        if code != 0 {
            return Err(format!("nem sikerült (kód {code})"));
        }
        Ok(tauri::async_runtime::spawn_blocking(state_json).await.unwrap_or(Value::Null))
    }
    #[cfg(not(windows))]
    {
        let _ = on;
        Err("csak Windowson".into())
    }
}

#[tauri::command]
pub fn rgb_open_site() -> Result<(), String> {
    crate::hub::open_external("https://openrgb.org/devices.html")
}
