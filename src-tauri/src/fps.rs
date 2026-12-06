// GlassFPS: FPS számláló játékokhoz átlátszó, kattintás-áteresztő overlay ablakkal.
// A képkocka-időket az Intel PresentMon (MIT licenc) méri ETW-n keresztül; a GlassHub első
// használatkor letölti a GitHubról (%LOCALAPPDATA%\Glass\tools\PresentMon). A mérést a
// GlassHub dolgozza fel: FPS, 1% / 0,1% low, képkocka-idő grafikon, játékmenetek összesítése.
// Az ETW-hez a felhasználónak a "Performance Log Users" csoport tagjának kell lennie (egyszeri
// engedély), vagy a mérés rendszergazdaként indul (UAC ablak minden indításkor).
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

const SESSION: &str = "GlassHubFPS";
const OVERLAY: &str = "fpsov";
const FALLBACK_URL: &str = "https://github.com/GameTechDev/PresentMon/releases/download/v2.3.0/PresentMon-2.3.0-x64.exe";
/// ezek nem játékok (a saját felületünk is rajzol)
const IGNORE: &[&str] = &["dwm.exe", "glasshub.exe", "msedgewebview2.exe", "explorer.exe", "presentmon.exe", "searchhost.exe", "startmenuexperiencehost.exe", "shellexperiencehost.exe", "textinputhost.exe", "applicationframehost.exe", "lockapp.exe", "steamwebhelper.exe", "nvidia overlay.exe", "nvcontainer.exe", "discord.exe", "chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "glassbrowser.exe"];

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub hotkey: String,
    pub pos: String,
    pub scale: f64,
    pub opacity: f64,
    pub items: Vec<String>,
    pub auto_hide: bool,
    pub start_with_hub: bool,
    pub admin_mode: bool,
    pub accent: String,
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            hotkey: "Alt+Shift+F".into(),
            pos: "tl".into(),
            scale: 1.0,
            opacity: 0.85,
            items: ["fps", "low", "ft", "graph", "cpu", "gpu", "temp", "ram"].iter().map(|s| s.to_string()).collect(),
            auto_hide: true,
            start_with_hub: false,
            admin_mode: false,
            accent: "aurora".into(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct SessionRec {
    pub app: String,
    pub start: u64,
    pub dur: f64,
    pub avg: f64,
    pub low1: f64,
    pub low01: f64,
    pub max: f64,
    pub frames: u64,
}

#[derive(Default)]
struct Proc {
    name: String,
    frames: VecDeque<(Instant, f32)>,
}
struct Sess {
    pid: u32,
    app: String,
    start_wall: u64,
    start: Instant,
    last: Instant,
    times: Vec<f32>,
    best_sec: f64,
    sec_start: Instant,
    sec_frames: u32,
}

#[derive(Default)]
struct State {
    procs: HashMap<u32, Proc>,
    sess: Option<Sess>,
    error: String,
    need_perm: bool,
}

struct Fps {
    st: Mutex<State>,
    running: AtomicBool,
    gen: AtomicU64,
    child: Mutex<Option<std::process::Child>>,
    stop_file: Mutex<Option<PathBuf>>,
    settings: Mutex<Settings>,
    app: OnceLock<tauri::AppHandle>,
    hk_thread: AtomicU64,
}
fn g() -> &'static Fps {
    static F: OnceLock<Fps> = OnceLock::new();
    F.get_or_init(|| Fps {
        st: Mutex::new(State::default()),
        running: AtomicBool::new(false),
        gen: AtomicU64::new(0),
        child: Mutex::new(None),
        stop_file: Mutex::new(None),
        settings: Mutex::new(crate::winutil::load_json(&settings_path())),
        app: OnceLock::new(),
        hk_thread: AtomicU64::new(0),
    })
}
fn dir() -> PathBuf {
    crate::winutil::glass_dir("fps")
}
fn settings_path() -> PathBuf {
    dir().join("settings.json")
}
fn history_path() -> PathBuf {
    dir().join("history.json")
}
fn pm_path() -> PathBuf {
    crate::winutil::tools_dir().join("PresentMon").join("PresentMon.exe")
}
fn supported() -> bool {
    cfg!(windows)
}

/* ---------- a mérés ---------- */
fn feed_line(cols: &mut Option<(usize, usize, usize)>, line: &str) {
    let f: Vec<&str> = line.split(',').collect();
    let Some((ia, ip, it)) = *cols else {
        // fejléc: az oszlopok helye (PresentMon 1.x: MsBetweenPresents, 2.x: FrameTime)
        let find = |names: &[&str]| f.iter().position(|c| names.iter().any(|n| c.trim().eq_ignore_ascii_case(n)));
        if let (Some(a), Some(p), Some(t)) = (find(&["Application"]), find(&["ProcessID"]), find(&["FrameTime", "MsBetweenPresents", "MsBetweenAppStart"])) {
            *cols = Some((a, p, t));
        }
        return;
    };
    let (Some(app), Some(pid), Some(ft)) = (f.get(ia), f.get(ip).and_then(|s| s.trim().parse::<u32>().ok()), f.get(it).and_then(|s| s.trim().parse::<f32>().ok())) else { return };
    if !(ft > 0.05 && ft < 5000.0) {
        return;
    }
    let now = Instant::now();
    let mut st = g().st.lock().unwrap();
    let p = st.procs.entry(pid).or_default();
    if p.name.is_empty() {
        p.name = app.trim().to_string();
    }
    p.frames.push_back((now, ft));
    while p.frames.front().map(|x| now.duration_since(x.0) > Duration::from_secs(12)).unwrap_or(false) {
        p.frames.pop_front();
    }
    if let Some(s) = st.sess.as_mut() {
        if s.pid == pid {
            s.last = now;
            if s.times.len() < 2_000_000 {
                s.times.push(ft);
            }
            s.sec_frames += 1;
            let el = now.duration_since(s.sec_start).as_secs_f64();
            if el >= 1.0 {
                s.best_sec = s.best_sec.max(s.sec_frames as f64 / el);
                s.sec_start = now;
                s.sec_frames = 0;
            }
        }
    }
}

fn reader<R: Read + Send + 'static>(r: R, gen: u64) {
    std::thread::spawn(move || {
        let mut cols = None;
        let br = std::io::BufReader::new(r);
        for line in br.lines() {
            let Ok(line) = line else { break };
            if g().gen.load(Ordering::SeqCst) != gen {
                break;
            }
            feed_line(&mut cols, &line);
        }
    });
}

/// rendszergazdai módban a PresentMon fájlba ír: azt olvassuk folyamatosan
fn tail(path: PathBuf, gen: u64) {
    std::thread::spawn(move || {
        let mut cols = None;
        let mut pos = 0u64;
        let mut buf = String::new();
        let started = Instant::now();
        while g().gen.load(Ordering::SeqCst) == gen {
            if let Ok(mut f) = std::fs::File::open(&path) {
                use std::io::{Seek, SeekFrom};
                let len = f.metadata().map(|m| m.len()).unwrap_or(0);
                if len < pos {
                    pos = 0;
                }
                if len > pos && f.seek(SeekFrom::Start(pos)).is_ok() {
                    let mut chunk = Vec::new();
                    if f.take(len - pos).read_to_end(&mut chunk).is_ok() {
                        pos += chunk.len() as u64;
                        buf.push_str(&String::from_utf8_lossy(&chunk));
                        // a teljes sorokat egyben dolgozzuk fel, a maradékot (félig kiírt sor) megtartjuk
                        if let Some(last_nl) = buf.rfind('\n') {
                            for line in buf[..last_nl].split('\n') {
                                feed_line(&mut cols, line.trim_end());
                            }
                            buf.drain(..=last_nl);
                        }
                    }
                }
            } else if started.elapsed() > Duration::from_secs(60) {
                g().st.lock().unwrap().error = "a rendszergazdai mérés nem indult el".into();
                g().running.store(false, Ordering::SeqCst);
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });
}

pub fn start(admin: bool) -> Result<(), String> {
    if !supported() {
        return Err("az FPS mérés jelenleg csak Windowson érhető el".into());
    }
    let pm = pm_path();
    if !pm.exists() {
        return Err("a PresentMon még nincs letöltve".into());
    }
    if g().running.load(Ordering::SeqCst) {
        return Ok(());
    }
    let gen = g().gen.fetch_add(1, Ordering::SeqCst) + 1;
    {
        let mut st = g().st.lock().unwrap();
        st.error.clear();
        st.need_perm = false;
        st.procs.clear();
    }
    if admin && !crate::winutil::is_elevated() {
        let csv = std::env::temp_dir().join("GlassHub").join("fps.csv");
        let stop = std::env::temp_dir().join("GlassHub").join("fps.stop");
        let _ = std::fs::create_dir_all(csv.parent().unwrap());
        let _ = std::fs::remove_file(&csv);
        let _ = std::fs::remove_file(&stop);
        use crate::winutil::ps_quote as q;
        let script = format!(
            "$pm={pm};$out={out};$stop={stop};$gh={gh}\n\
             $p=Start-Process -FilePath $pm -ArgumentList @('--output_file',('\"'+$out+'\"'),'--session_name','{SESSION}','--stop_existing_session') -PassThru -WindowStyle Hidden\n\
             while(-not $p.HasExited -and -not (Test-Path $stop) -and (Get-Process -Id $gh -ErrorAction SilentlyContinue)){{Start-Sleep -Milliseconds 400}}\n\
             if(-not $p.HasExited){{Stop-Process -Id $p.Id -Force}}\n\
             Start-Process -FilePath $pm -ArgumentList @('--terminate_existing_session','--session_name','{SESSION}') -WindowStyle Hidden -Wait\n\
             Remove-Item $stop -ErrorAction SilentlyContinue",
            pm = q(&pm.display().to_string()),
            out = q(&csv.display().to_string()),
            stop = q(&stop.display().to_string()),
            gh = std::process::id()
        );
        crate::winutil::powershell_admin(&script, false)?;
        *g().stop_file.lock().unwrap() = Some(stop);
        g().running.store(true, Ordering::SeqCst);
        tail(csv, gen);
        return Ok(());
    }
    let mut child = crate::winutil::hidden(std::process::Command::new(&pm).args(["--output_stdout", "--session_name", SESSION, "--stop_existing_session"]))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("a PresentMon nem indítható: {e}"))?;
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    reader(out, gen);
    let errbuf = Arc::new(Mutex::new(String::new()));
    {
        let eb = errbuf.clone();
        std::thread::spawn(move || {
            for l in std::io::BufReader::new(err).lines().map_while(Result::ok) {
                let mut e = eb.lock().unwrap();
                if e.len() < 4000 {
                    e.push_str(&l);
                    e.push('\n');
                }
            }
        });
    }
    *g().child.lock().unwrap() = Some(child);
    g().running.store(true, Ordering::SeqCst);
    // figyelő: ha a PresentMon kilép (pl. nincs jogosultság), jelezzük
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(300));
        if g().gen.load(Ordering::SeqCst) != gen {
            break;
        }
        let mut c = g().child.lock().unwrap();
        let Some(ch) = c.as_mut() else { break };
        if let Ok(Some(status)) = ch.try_wait() {
            *c = None;
            drop(c);
            std::thread::sleep(Duration::from_millis(200));
            let e = errbuf.lock().unwrap().clone();
            let low = e.to_lowercase();
            let mut st = g().st.lock().unwrap();
            if low.contains("performance log users") || low.contains("administrator") || low.contains("elevat") || low.contains("access is denied") || low.contains("access denied") {
                st.need_perm = true;
                st.error = "A méréshez engedély kell (Performance Log Users csoport vagy rendszergazdai mód).".into();
            } else {
                st.error = format!("A PresentMon leállt ({}): {}", status.code().unwrap_or(-1), e.lines().find(|l| !l.trim().is_empty()).unwrap_or(""));
            }
            g().running.store(false, Ordering::SeqCst);
            break;
        }
    });
    Ok(())
}

pub fn stop() {
    g().gen.fetch_add(1, Ordering::SeqCst);
    if let Some(mut c) = g().child.lock().unwrap().take() {
        let _ = c.kill();
        let _ = c.wait();
        // az ETW munkamenet lezárása
        let pm = pm_path();
        if pm.exists() {
            let _ = crate::winutil::hidden(std::process::Command::new(pm).args(["--terminate_existing_session", "--session_name", SESSION])).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
        }
    }
    if let Some(s) = g().stop_file.lock().unwrap().take() {
        let _ = std::fs::write(s, b"1");
    }
    g().running.store(false, Ordering::SeqCst);
    finish_session();
}

/* ---------- melyik játékot mutassuk ---------- */
#[cfg(windows)]
fn foreground_pid() -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let h = GetForegroundWindow();
        let mut pid = 0u32;
        if !h.is_null() {
            GetWindowThreadProcessId(h, &mut pid);
        }
        pid
    }
}
#[cfg(not(windows))]
fn foreground_pid() -> u32 {
    0
}

fn ignored(name: &str) -> bool {
    let n = name.to_lowercase();
    IGNORE.contains(&n.as_str())
}

fn pctl_low(times: &mut [f32], frac: f64) -> f64 {
    if times.is_empty() {
        return 0.0;
    }
    times.sort_unstable_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    pctl_sorted(times, frac)
}
/// a csökkenő sorrendbe rendezett képkocka-időkből (a leglassabbak elöl) az 1% / 0,1% low FPS
fn pctl_sorted(times: &[f32], frac: f64) -> f64 {
    if times.is_empty() {
        return 0.0;
    }
    let n = ((times.len() as f64 * frac).ceil() as usize).max(1);
    let avg = times[..n].iter().map(|&x| x as f64).sum::<f64>() / n as f64;
    if avg > 0.0 {
        1000.0 / avg
    } else {
        0.0
    }
}

fn finish_session() {
    let s = g().st.lock().unwrap().sess.take();
    let Some(mut s) = s else { return };
    let dur = s.last.duration_since(s.start).as_secs_f64();
    if dur < 20.0 || s.times.len() < 100 {
        return;
    }
    let total: f64 = s.times.iter().map(|&x| x as f64).sum();
    let frames = s.times.len() as u64;
    let rec = SessionRec {
        app: s.app.clone(),
        start: s.start_wall,
        dur,
        avg: if total > 0.0 { frames as f64 * 1000.0 / total } else { 0.0 },
        low1: pctl_low(&mut s.times, 0.01),
        low01: pctl_sorted(&s.times, 0.001),
        max: s.best_sec,
        frames,
    };
    let mut h: Vec<SessionRec> = crate::winutil::load_json(&history_path());
    h.insert(0, rec);
    h.truncate(60);
    let _ = crate::winutil::save_json(&history_path(), &h);
    if let Some(app) = g().app.get() {
        let _ = app.emit("fps-history", ());
    }
}

/// a jelenlegi játék mérése (overlay és a fül számára)
pub fn current() -> Value {
    let fg = foreground_pid();
    let now = Instant::now();
    let mut st = g().st.lock().unwrap();
    st.procs.retain(|_, p| p.frames.back().map(|f| now.duration_since(f.0) < Duration::from_secs(10)).unwrap_or(false));
    let recent = |p: &Proc| p.frames.iter().rev().take_while(|f| now.duration_since(f.0) < Duration::from_secs(2)).count();
    let pick = st
        .procs
        .get(&fg)
        .filter(|p| recent(p) > 2 && !ignored(&p.name))
        .map(|_| fg)
        .or_else(|| st.procs.iter().filter(|(_, p)| !ignored(&p.name)).max_by_key(|(_, p)| recent(p)).filter(|(_, p)| recent(p) > 10).map(|(k, _)| *k));
    let mut out = json!({ "running": g().running.load(Ordering::Relaxed), "app": null });
    let mut list: Vec<Value> = st.procs.iter().filter(|(_, p)| recent(p) > 0).map(|(pid, p)| json!({ "pid": pid, "name": p.name, "fps": recent(p) as f64 / 2.0 })).collect();
    list.sort_by(|a, b| b["fps"].as_f64().partial_cmp(&a["fps"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
    out["apps"] = json!(list);
    // játékmenet váltás: az előző lezárása
    let switch = match (&st.sess, pick) {
        (Some(s), Some(p)) => s.pid != p,
        (Some(s), None) => now.duration_since(s.last) > Duration::from_secs(6),
        (None, _) => false,
    };
    if switch {
        drop(st);
        finish_session();
        st = g().st.lock().unwrap();
    }
    let Some(pid) = pick else { return out };
    let p = &st.procs[&pid];
    let name = p.name.clone();
    let last1: Vec<f32> = p.frames.iter().rev().take_while(|f| now.duration_since(f.0) < Duration::from_secs(1)).map(|f| f.1).collect();
    let mut last10: Vec<f32> = p.frames.iter().map(|f| f.1).collect();
    let graph: Vec<f32> = p.frames.iter().rev().take(150).map(|f| f.1).collect::<Vec<_>>().into_iter().rev().collect();
    let avg_ft = if last1.is_empty() { 0.0 } else { last1.iter().map(|&x| x as f64).sum::<f64>() / last1.len() as f64 };
    let fps = if avg_ft > 0.0 { 1000.0 / avg_ft } else { 0.0 };
    // egyszer rendezünk, mindkét érték ebből jön (az overlay másodpercenként többször kéri)
    last10.sort_unstable_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let low1 = pctl_sorted(&last10, 0.01);
    let low01 = pctl_sorted(&last10, 0.001);
    if st.sess.is_none() {
        st.sess = Some(Sess { pid, app: name.clone(), start_wall: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0), start: now, last: now, times: Vec::new(), best_sec: 0.0, sec_start: now, sec_frames: 0 });
    }
    let sess_dur = st.sess.as_ref().map(|s| now.duration_since(s.start).as_secs()).unwrap_or(0);
    out["app"] = json!(name);
    out["pid"] = json!(pid);
    out["fps"] = json!(fps);
    out["ft"] = json!(avg_ft);
    out["low1"] = json!(low1);
    out["low01"] = json!(low01);
    out["graph"] = json!(graph);
    out["sess"] = json!(sess_dur);
    out
}

/* ---------- overlay ablak ---------- */
fn overlay_place(app: &tauri::AppHandle, w: f64, h: f64) {
    let Some(win) = app.get_webview_window(OVERLAY) else { return };
    let set = g().settings.lock().unwrap().clone();
    let mon = win.current_monitor().ok().flatten().or_else(|| app.primary_monitor().ok().flatten());
    let Some(m) = mon else { return };
    let sf = m.scale_factor();
    let (pw, ph) = ((w * sf).round() as i32, (h * sf).round() as i32);
    let margin = (14.0 * sf) as i32;
    let (mx, my) = (m.position().x, m.position().y);
    let (mw, mh) = (m.size().width as i32, m.size().height as i32);
    let x = if set.pos.ends_with('r') { mx + mw - pw - margin } else if set.pos.ends_with('c') { mx + (mw - pw) / 2 } else { mx + margin };
    let y = if set.pos.starts_with('b') { my + mh - ph - margin * 4 } else { my + margin };
    let _ = win.set_size(tauri::PhysicalSize::new(pw.max(1) as u32, ph.max(1) as u32));
    let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
}

pub fn overlay_on(app: &tauri::AppHandle) -> bool {
    app.get_webview_window(OVERLAY).is_some()
}

pub fn set_overlay(app: &tauri::AppHandle, on: bool) -> Result<(), String> {
    if !on {
        if let Some(w) = app.get_webview_window(OVERLAY) {
            let _ = w.destroy();
        }
        let _ = app.emit("fps-overlay", false);
        return Ok(());
    }
    if !supported() {
        return Err("az overlay jelenleg csak Windowson érhető el".into());
    }
    if overlay_on(app) {
        return Ok(());
    }
    // a mérés is induljon el, ha még nem fut
    if !g().running.load(Ordering::SeqCst) && pm_path().exists() {
        let admin = g().settings.lock().unwrap().admin_mode;
        let _ = start(admin);
    }
    #[allow(unused_mut)]
    let mut b = tauri::WebviewWindowBuilder::new(app, OVERLAY, tauri::WebviewUrl::App("m/fps/overlay.html".into()))
        .title("GlassFPS")
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .shadow(false)
        .inner_size(240.0, 120.0)
        .position(20.0, 20.0)
        .visible(false);
    #[cfg(not(target_os = "macos"))]
    {
        b = b.transparent(true);
    }
    let w = b.build().map_err(|e| e.to_string())?;
    let _ = w.set_ignore_cursor_events(true);
    let _ = app.emit("fps-overlay", true);
    Ok(())
}

/* ---------- gyorsbillentyű (Windows RegisterHotKey) ---------- */
#[cfg(windows)]
fn parse_hotkey(s: &str) -> Option<(u32, u32)> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT};
    let mut mods = MOD_NOREPEAT;
    let mut vk = 0u32;
    for p in s.split('+') {
        match p.trim().to_lowercase().as_str() {
            "ctrl" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            k if k.len() == 1 => vk = k.to_ascii_uppercase().as_bytes()[0] as u32,
            k if k.starts_with('f') => vk = 0x6F + k[1..].parse::<u32>().ok()?,
            _ => return None,
        }
    }
    (vk != 0).then_some((mods, vk))
}

#[cfg(windows)]
fn hotkey_thread(app: tauri::AppHandle) {
    std::thread::spawn(move || unsafe {
        use windows_sys::Win32::System::Threading::GetCurrentThreadId;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_APP, WM_HOTKEY};
        g().hk_thread.store(GetCurrentThreadId() as u64, Ordering::SeqCst);
        let reg = || {
            UnregisterHotKey(std::ptr::null_mut(), 1);
            let hk = g().settings.lock().unwrap().hotkey.clone();
            if let Some((m, vk)) = parse_hotkey(&hk) {
                if RegisterHotKey(std::ptr::null_mut(), 1, m, vk) == 0 {
                    log::warn!("GlassFPS: a gyorsbillentyű ({hk}) foglalt");
                }
            }
        };
        reg();
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_HOTKEY {
                let a = app.clone();
                let _ = app.run_on_main_thread(move || {
                    let on = overlay_on(&a);
                    if let Err(e) = set_overlay(&a, !on) {
                        log::warn!("GlassFPS overlay: {e}");
                    }
                });
            } else if msg.message == WM_APP + 7 {
                reg();
            }
        }
    });
}
fn rehotkey() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};
        let t = g().hk_thread.load(Ordering::SeqCst) as u32;
        if t != 0 {
            PostThreadMessageW(t, WM_APP + 7, 0, 0);
        }
    }
}

pub fn setup(app: &tauri::App) {
    let h = app.handle().clone();
    let _ = g().app.set(h.clone());
    if !supported() {
        return;
    }
    #[cfg(windows)]
    hotkey_thread(h.clone());
    if g().settings.lock().unwrap().start_with_hub && pm_path().exists() && !g().settings.lock().unwrap().admin_mode {
        let _ = start(false);
        let _ = set_overlay(&h, true);
    }
}
pub fn shutdown() {
    if g().running.load(Ordering::SeqCst) {
        stop();
    }
}

/* ---------- parancsok ---------- */
#[tauri::command]
pub fn f_state(app: tauri::AppHandle) -> Value {
    let st = g().st.lock().unwrap();
    json!({
        "supported": supported(),
        "installed": pm_path().exists(),
        "running": g().running.load(Ordering::SeqCst),
        "need_perm": st.need_perm,
        "error": st.error,
        "overlay": overlay_on(&app),
        "elevated": crate::winutil::is_elevated(),
        "settings": *g().settings.lock().unwrap(),
    })
}

#[tauri::command]
pub async fn f_install(app: tauri::AppHandle) -> Result<(), String> {
    if !supported() {
        return Err("csak Windowson".into());
    }
    let mut url = FALLBACK_URL.to_string();
    if let Ok(v) = crate::winutil::get_json("https://api.github.com/repos/GameTechDev/PresentMon/releases?per_page=20").await {
        'o: for rel in v.as_array().cloned().unwrap_or_default() {
            if rel["prerelease"].as_bool().unwrap_or(false) {
                continue;
            }
            for a in rel["assets"].as_array().cloned().unwrap_or_default() {
                let n = a["name"].as_str().unwrap_or("");
                if n.starts_with("PresentMon-") && n.ends_with("-x64.exe") && !n.contains("Capture") {
                    if let Some(u) = a["browser_download_url"].as_str() {
                        url = u.to_string();
                        break 'o;
                    }
                }
            }
        }
    }
    crate::winutil::download(&app, "fps-dl", &url, &pm_path()).await
}

#[tauri::command]
pub fn f_start(admin: Option<bool>) -> Result<(), String> {
    let admin = admin.unwrap_or_else(|| g().settings.lock().unwrap().admin_mode);
    start(admin)
}
// ablakot létrehozó/bezáró parancsok aszinkronok: Windowson a szinkron parancsból nyitott ablak holtpontot okozhat
#[tauri::command]
pub async fn f_stop(app: tauri::AppHandle) {
    let _ = set_overlay(&app, false);
    stop();
}
#[tauri::command]
pub fn f_current() -> Value {
    current()
}
#[tauri::command]
pub async fn f_overlay(app: tauri::AppHandle, on: bool) -> Result<(), String> {
    set_overlay(&app, on)
}
/// az overlay ablak a tartalma méretére igazodik (CSS pixel)
#[tauri::command]
pub fn f_overlay_fit(app: tauri::AppHandle, w: f64, h: f64) {
    overlay_place(&app, w, h);
    if let Some(win) = app.get_webview_window(OVERLAY) {
        if !win.is_visible().unwrap_or(true) {
            let _ = win.show();
            let _ = win.set_ignore_cursor_events(true);
        }
    }
}
#[tauri::command]
pub fn f_overlay_data() -> Value {
    let mut c = current();
    let sys = crate::status::snapshot(false);
    c["sys"] = sys;
    c["settings"] = json!(*g().settings.lock().unwrap());
    c
}
#[tauri::command]
pub fn f_set_settings(app: tauri::AppHandle, settings: Settings) -> Result<(), String> {
    let old_hk = g().settings.lock().unwrap().hotkey.clone();
    *g().settings.lock().unwrap() = settings.clone();
    crate::winutil::save_json(&settings_path(), &settings)?;
    if old_hk != settings.hotkey {
        rehotkey();
    }
    let _ = app.emit_to(OVERLAY, "fps-settings", ());
    Ok(())
}
#[tauri::command]
pub fn f_history() -> Vec<SessionRec> {
    crate::winutil::load_json(&history_path())
}
#[tauri::command]
pub fn f_history_clear() -> Result<(), String> {
    crate::winutil::save_json(&history_path(), &Vec::<SessionRec>::new())
}
/// egyszeri engedély: a felhasználó a "Performance Log Users" csoportba kerül (UAC), utána ki-be jelentkezés kell
#[tauri::command]
pub async fn f_grant() -> Result<(), String> {
    let user = std::env::var("USERNAME").unwrap_or_default();
    let dom = std::env::var("USERDOMAIN").unwrap_or_default();
    if user.is_empty() {
        return Err("ismeretlen felhasználó".into());
    }
    let who = if dom.is_empty() { user } else { format!("{dom}\\{user}") };
    let script = format!("try {{ Add-LocalGroupMember -SID 'S-1-5-32-559' -Member {} -ErrorAction Stop; exit 0 }} catch {{ if ($_.Exception.Message -match 'already|már') {{ exit 0 }}; exit 5 }}", crate::winutil::ps_quote(&who));
    let code = tauri::async_runtime::spawn_blocking(move || crate::winutil::powershell_admin(&script, true)).await.map_err(|e| e.to_string())??;
    if code != 0 {
        return Err("nem sikerült a csoporthoz adni".into());
    }
    Ok(())
}
