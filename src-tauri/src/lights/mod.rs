// GlassLights: minden RGB világítás egy helyen. Az eszközöket az OpenRGB (GPL, külön program) kezeli,
// amit a GlassHub első használatkor letölt és háttérszerverként indít; a GlassHub az OpenRGB SDK
// protokollján vezérli az összes eszközt: szoftveres effektek (szivárvány, hullám, lélegzés,
// hőmérséklet szerinti szín…), az eszközök saját hardveres módjai, OpenRGB profilok.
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

struct L {
    client: Mutex<Option<Client>>,
    devices: Mutex<Vec<Device>>,
    settings: Mutex<Settings>,
    gen: AtomicU64,
    running: AtomicBool,
    child: Mutex<Option<std::process::Child>>,
    error: Mutex<String>,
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
    })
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
fn exe_path() -> Option<PathBuf> {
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
    *l().devices.lock().unwrap() = devs;
    *l().client.lock().unwrap() = Some(c);
    l().error.lock().unwrap().clear();
    Ok(())
}
fn connected() -> bool {
    l().client.lock().unwrap().is_some()
}
fn reload_devices() -> Result<(), String> {
    let mut g = l().client.lock().unwrap();
    let c = g.as_mut().ok_or("nincs kapcsolat")?;
    match c.devices() {
        Ok(d) => {
            *l().devices.lock().unwrap() = d;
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
    let args = format!("--server --server-port {}", orgb::PORT);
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
        if let Some(d) = exe.parent() {
            c.current_dir(d);
        }
        let ch = crate::winutil::hidden(&mut c).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map_err(|e| format!("az OpenRGB nem indítható: {e}"))?;
        *l().child.lock().unwrap() = Some(ch);
    }
    Ok(())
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

/// az effekt futtatása: animált effektnél 30 kép/mp, statikusnál egyszer (és 10 mp-enként frissítve)
fn run_effect() {
    let gen = l().gen.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        l().running.store(true, Ordering::SeqCst);
        let t0 = Instant::now();
        let mut custom_done: Vec<String> = Vec::new();
        let mut last_static = Instant::now() - Duration::from_secs(60);
        let mut temp = (0.0, 0.0, 0.0);
        let mut last_temp = Instant::now() - Duration::from_secs(10);
        let mut last_poll = Instant::now();
        while l().gen.load(Ordering::SeqCst) == gen {
            let s = l().settings.lock().unwrap().clone();
            let anim = animated(&s.effect);
            if !anim && last_static.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            if s.effect == "temp" && last_temp.elapsed() > Duration::from_millis(1000) {
                temp = temp_color(&s.temp_src);
                last_temp = Instant::now();
            }
            let devs = l().devices.lock().unwrap().clone();
            let t = t0.elapsed().as_secs_f32();
            {
                let mut g = l().client.lock().unwrap();
                let Some(c) = g.as_mut() else { break };
                // eszközlista változott (pl. az OpenRGB közben talált újakat)
                if last_poll.elapsed() > Duration::from_secs(2) {
                    last_poll = Instant::now();
                    if c.poll_changed() {
                        if let Ok(d) = c.devices() {
                            *l().devices.lock().unwrap() = d;
                            custom_done.clear();
                        }
                    }
                }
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
                    break;
                }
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
    let s = l().settings.lock().unwrap().clone();
    let _ = crate::winutil::save_json(&settings_path(), &s);
}

/// GlassHub indulásakor: ha be van kapcsolva, kapcsolódás és az utolsó effekt alkalmazása
pub fn setup(_app: &tauri::App) {
    if !l().settings.lock().unwrap().auto_apply {
        return;
    }
    std::thread::spawn(|| {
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
    if let Some(mut c) = l().child.lock().unwrap().take() {
        let _ = c.kill();
    }
}

fn task_exists() -> bool {
    #[cfg(windows)]
    {
        crate::winutil::hidden(std::process::Command::new("schtasks.exe").args(["/Query", "/TN", TASK])).output().map(|o| o.status.success()).unwrap_or(false)
    }
    #[cfg(not(windows))]
    false
}

/* ---------- parancsok ---------- */
fn state_json() -> Value {
    let devs = l().devices.lock().unwrap().clone();
    let s = l().settings.lock().unwrap().clone();
    json!({
        "installed": exe_path().is_some(),
        "exe": exe_path().map(|p| p.display().to_string()),
        "connected": connected(),
        "running": l().running.load(Ordering::SeqCst),
        "error": *l().error.lock().unwrap(),
        "task": task_exists(),
        "elevated": crate::winutil::is_elevated(),
        "platform": std::env::consts::OS,
        "settings": s,
        "devices": devs.iter().map(|d| json!({
            "key": key(d), "idx": d.idx, "name": d.name, "vendor": d.vendor, "kind": orgb::kind_name(d.kind), "desc": d.desc, "location": d.location,
            "leds": d.colors.len(), "zones": d.zones, "active_mode": d.active_mode,
            "modes": d.modes.iter().map(|m| json!({ "name": m.name, "colors": m.colors_max > 0 || !m.colors.is_empty() || m.color_mode == orgb::COLOR_MODE_PER_LED, "speed": m.flags & orgb::MODE_HAS_SPEED != 0 })).collect::<Vec<_>>(),
            "direct": d.direct_mode().is_some(),
        })).collect::<Vec<_>>(),
    })
}

#[tauri::command]
pub fn rgb_state() -> Value {
    state_json()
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
        if !connected() {
            connect()?;
            run_effect();
        } else {
            reload_devices()?;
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
pub async fn rgb_install(app: tauri::AppHandle) -> Result<Value, String> {
    let mac = cfg!(target_os = "macos");
    let arm = cfg!(target_arch = "aarch64");
    let want = if !mac { "Windows_64" } else if arm { "MacOS_ARM64" } else { "MacOS_Intel" };
    let mut url = (if !mac { FALLBACK_WIN } else if arm { FALLBACK_MAC_ARM } else { FALLBACK_MAC_X64 }).to_string();
    if let Ok(v) = crate::winutil::get_json("https://codeberg.org/api/v1/repos/OpenRGB/OpenRGB/releases?limit=15").await {
        'o: for rel in v.as_array().cloned().unwrap_or_default() {
            if rel["prerelease"].as_bool().unwrap_or(false) || rel["draft"].as_bool().unwrap_or(false) {
                continue;
            }
            for a in rel["assets"].as_array().cloned().unwrap_or_default() {
                let n = a["name"].as_str().unwrap_or("");
                if n.contains(want) && n.ends_with(".zip") {
                    if let Some(u) = a["browser_download_url"].as_str() {
                        url = u.to_string();
                        break 'o;
                    }
                }
            }
        }
    }
    let dir = crate::winutil::tools_dir().join("OpenRGB");
    let zip = crate::winutil::tools_dir().join("openrgb.zip");
    crate::winutil::download(&app, "rgb-dl", &url, &zip).await?;
    let d2 = dir.clone();
    let z2 = zip.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let _ = std::fs::remove_dir_all(&d2);
        std::fs::create_dir_all(&d2).map_err(|e| e.to_string())?;
        let f = std::fs::File::open(&z2).map_err(|e| e.to_string())?;
        let mut a = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
        a.extract(&d2).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        if let Some(p) = find_exe(&d2) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::remove_file(&z2);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;
    if exe_path().is_none() {
        return Err("a letöltött csomagban nincs OpenRGB program".into());
    }
    Ok(state_json())
}

#[tauri::command]
pub fn rgb_set(app: tauri::AppHandle, settings: Settings) -> Result<(), String> {
    let restart = {
        let mut s = l().settings.lock().unwrap();
        let r = s.effect != settings.effect || s.disabled != settings.disabled;
        *s = settings;
        r
    };
    save_settings();
    if connected() && (restart || !l().running.load(Ordering::SeqCst)) {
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
        if code != 0 {
            return Err(format!("nem sikerült (kód {code})"));
        }
        Ok(state_json())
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
