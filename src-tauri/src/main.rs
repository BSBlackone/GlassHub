// GlassHub – Tauri (Rust) háttér
// Az összes Glass alkalmazás indítása, telepítése és frissítése (GitHub Releases), közös eszköz-címjegyzék.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(all(windows, target_env = "gnu"))]
mod wv2shim;
mod sys;

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tauri::{Emitter, Manager};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/* ---------- napló (%LOCALAPPDATA%\GlassHub\glasshub.log) ---------- */
struct FileLog(std::sync::Mutex<Option<std::fs::File>>);
impl log::Log for FileLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }
    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        if let Some(f) = self.0.lock().unwrap().as_mut() {
            use std::io::Write;
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let _ = writeln!(f, "{t} {} {}", r.level(), r.args());
        }
    }
    fn flush(&self) {}
}
fn local_dir(name: &str) -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join(name)
}
fn hub_dir() -> PathBuf {
    local_dir("GlassHub")
}
/// a Glass alkalmazások közös adatmappája (címjegyzék stb.)
fn shared_dir() -> PathBuf {
    local_dir("Glass")
}
fn apps_dir() -> PathBuf {
    hub_dir().join("apps")
}
fn init_log() {
    let dir = hub_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("glasshub.log");
    if std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    let f = std::fs::OpenOptions::new().create(true).append(true).open(path).ok();
    static LOG: OnceLock<FileLog> = OnceLock::new();
    let l = LOG.get_or_init(|| FileLog(std::sync::Mutex::new(f)));
    if log::set_logger(l).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

fn hidden(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// \\?\ előtag nélküli, abszolút út
fn clean_path(p: &Path) -> PathBuf {
    let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = p.display().to_string();
    PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
}
fn same_path(a: &str, b: &str) -> bool {
    let n = |s: &str| s.trim_start_matches(r"\\?\").replace('/', "\\").to_lowercase();
    n(a) == n(b)
}

/* ---------- alap infók ---------- */
#[derive(Serialize)]
struct AppInfo {
    hostname: String,
    version: String,
    apps_dir: String,
    shared_dir: String,
    exe: String,
}
#[tauri::command]
fn app_info(app: tauri::AppHandle) -> AppInfo {
    AppInfo {
        hostname: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "GlassHub".into()),
        version: app.package_info().version.to_string(),
        apps_dir: apps_dir().display().to_string(),
        shared_dir: shared_dir().display().to_string(),
        exe: std::env::current_exe().map(|p| clean_path(&p).display().to_string()).unwrap_or_default(),
    }
}

/* ---------- alkalmazások felderítése ---------- */
#[derive(Serialize)]
struct Probe {
    path: String,
    exists: bool,
    version: Option<String>,
    running: bool,
    size: u64,
    modified: u64,
}
#[tauri::command]
async fn probe(paths: Vec<String>) -> Vec<Probe> {
    tauri::async_runtime::spawn_blocking(move || {
        let procs = sys::processes();
        paths
            .into_iter()
            .map(|p| {
                let meta = std::fs::metadata(&p).ok().filter(|m| m.is_file());
                let exists = meta.is_some();
                Probe {
                    version: if exists { sys::file_version(&p) } else { None },
                    running: exists && procs.iter().any(|(_, ip)| same_path(ip, &p)),
                    size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                    modified: meta
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0),
                    exists,
                    path: p,
                }
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
fn launch(path: String, args: Vec<String>) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err("A program nem található: ".to_string() + &path);
    }
    if !path.to_lowercase().ends_with(".exe") {
        return Err("Csak .exe indítható".into());
    }
    log::info!("indítás: {path} {args:?}");
    std::process::Command::new(&p)
        .args(args)
        .current_dir(p.parent().unwrap_or(Path::new(".")))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Nem sikerült elindítani: {e}"))
}

/// a futó példány(ok) bezárása: előbb udvariasan, majd ha kell, kényszerítve
#[tauri::command]
async fn close_app(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pids: Vec<u32> = sys::processes().into_iter().filter(|(_, p)| same_path(p, &path)).map(|(pid, _)| pid).collect();
        if pids.is_empty() {
            return Ok(());
        }
        for pid in &pids {
            let _ = hidden(std::process::Command::new("taskkill.exe").args(["/PID", &pid.to_string()])).output();
        }
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if !sys::processes().iter().any(|(_, p)| same_path(p, &path)) {
                return Ok(());
            }
        }
        for pid in &pids {
            let _ = hidden(std::process::Command::new("taskkill.exe").args(["/F", "/PID", &pid.to_string()])).output();
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
        if sys::processes().iter().any(|(_, p)| same_path(p, &path)) {
            Err("Nem sikerült bezárni a programot".into())
        } else {
            Ok(())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/* ---------- letöltés (Windows beépített curl.exe), haladás eseményekkel ---------- */
fn check_url(url: &str) -> Result<(), String> {
    if url.starts_with("https://github.com/") || url.starts_with("https://objects.githubusercontent.com/") {
        Ok(())
    } else {
        Err("Csak GitHubról lehet letölteni".into())
    }
}

fn download(app: &tauri::AppHandle, id: &str, url: &str, dest: &Path, total: u64) -> Result<(), String> {
    let _ = std::fs::remove_file(dest);
    let mut cmd = std::process::Command::new("curl.exe");
    cmd.args(["-L", "--fail", "--silent", "--show-error", "--retry", "2", "-o"]).arg(dest).arg(url);
    cmd.stderr(std::process::Stdio::piped()).stdout(std::process::Stdio::null());
    let mut child = hidden(&mut cmd).spawn().map_err(|e| format!("Letöltés sikertelen (curl.exe): {e}"))?;
    loop {
        let got = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
        let _ = app.emit("dl", serde_json::json!({ "id": id, "got": got, "total": total }));
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(150)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let _ = std::fs::remove_file(dest);
        return Err(format!("Letöltés sikertelen: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let mut head = [0u8; 2];
    let ok = std::fs::File::open(dest).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).is_ok();
    let len = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    if !ok || &head != b"MZ" || len < 100_000 {
        let _ = std::fs::remove_file(dest);
        return Err("A letöltött fájl nem érvényes program".into());
    }
    let _ = app.emit("dl", serde_json::json!({ "id": id, "got": len, "total": len }));
    Ok(())
}

/// telepítés vagy frissítés: a fájl a dest helyére kerül (a régi .old.exe néven félre, majd törölve)
#[tauri::command]
async fn install_app(app: tauri::AppHandle, id: String, url: String, dest: String, total: u64) -> Result<String, String> {
    check_url(&url)?;
    if !dest.to_lowercase().ends_with(".exe") {
        return Err("Érvénytelen célfájl".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let dest = PathBuf::from(&dest);
        let dir = dest.parent().ok_or("ismeretlen célmappa")?.to_path_buf();
        std::fs::create_dir_all(&dir).map_err(|e| format!("A mappa nem hozható létre: {e}"))?;
        if sys::processes().iter().any(|(_, p)| same_path(p, &dest.display().to_string())) {
            return Err("A program fut – előbb zárd be".to_string());
        }
        let stem = dest.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "app".into());
        let new = dir.join(format!("{stem}.new.exe"));
        let old = dir.join(format!("{stem}.old.exe"));
        log::info!("telepítés: {url} → {}", dest.display());
        download(&app, &id, &url, &new, total)?;
        if dest.exists() {
            let _ = std::fs::remove_file(&old);
            std::fs::rename(&dest, &old).map_err(|e| {
                let _ = std::fs::remove_file(&new);
                format!("A régi verziót nem sikerült félretenni: {e}")
            })?;
        }
        if let Err(e) = std::fs::rename(&new, &dest) {
            let _ = std::fs::rename(&old, &dest);
            return Err(format!("Az új verziót nem sikerült a helyére tenni: {e}"));
        }
        let _ = std::fs::remove_file(&old);
        log::info!("telepítés kész: {}", dest.display());
        Ok(clean_path(&dest).display().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// csak a GlassHub saját alkalmazásmappájából töröl fájlt
#[tauri::command]
fn remove_app(path: String) -> Result<(), String> {
    let p = clean_path(Path::new(&path));
    let root = clean_path(&apps_dir());
    if !p.display().to_string().to_lowercase().starts_with(&root.display().to_string().to_lowercase()) {
        return Err("Ezt a programot nem a GlassHub telepítette, ezért nem törlöm – csak a listából veszem ki".into());
    }
    if sys::processes().iter().any(|(_, ip)| same_path(ip, &p.display().to_string())) {
        return Err("A program fut – előbb zárd be".into());
    }
    std::fs::remove_file(&p).map_err(|e| e.to_string())?;
    if let Some(dir) = p.parent() {
        let _ = std::fs::remove_dir(dir); // csak ha üres
    }
    Ok(())
}

#[tauri::command]
fn open_folder(path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    let mut c = std::process::Command::new("explorer.exe");
    if p.is_file() {
        c.arg(format!("/select,{}", p.display()));
    } else {
        let _ = std::fs::create_dir_all(&p);
        c.arg(&p);
    }
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://github.com/") {
        return Err("nem engedélyezett cím".into());
    }
    std::process::Command::new("explorer.exe").arg(&url).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// asztali parancsikon (PowerShell + WScript.Shell)
#[tauri::command]
async fn shortcut(path: String, name: String) -> Result<(), String> {
    if !Path::new(&path).is_file() {
        return Err("A program nem található".into());
    }
    let name: String = name.chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-').collect();
    let esc = |s: &str| s.replace('\'', "''");
    let dir = Path::new(&path).parent().map(|d| d.display().to_string()).unwrap_or_default();
    let script = format!(
        "$d=[Environment]::GetFolderPath('Desktop');$s=(New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $d '{n}.lnk'));$s.TargetPath='{p}';$s.WorkingDirectory='{w}';$s.IconLocation='{p},0';$s.Save()",
        n = esc(&name),
        p = esc(&path),
        w = esc(&dir)
    );
    tauri::async_runtime::spawn_blocking(move || {
        let out = hidden(std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &script]))
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/* ---------- indítás a Windowszal ---------- */
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[tauri::command]
fn autostart_get() -> bool {
    hidden(std::process::Command::new("reg.exe").args(["query", RUN_KEY, "/v", "GlassHub"]))
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}
#[tauri::command]
fn autostart_set(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map(|p| clean_path(&p)).map_err(|e| e.to_string())?;
    let mut c = std::process::Command::new("reg.exe");
    if on {
        c.args(["add", RUN_KEY, "/v", "GlassHub", "/t", "REG_SZ", "/f", "/d"]).arg(format!("\"{}\" --minimized", exe.display()));
    } else {
        c.args(["delete", RUN_KEY, "/v", "GlassHub", "/f"]);
    }
    let out = hidden(&mut c).output().map_err(|e| e.to_string())?;
    if out.status.success() || !on {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/* ---------- közös címjegyzék: %LOCALAPPDATA%\Glass\devices.json ---------- */
#[tauri::command]
fn devices_load() -> serde_json::Value {
    std::fs::read_to_string(shared_dir().join("devices.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| serde_json::json!({ "version": 1, "devices": [] }))
}
#[tauri::command]
fn devices_save(data: serde_json::Value) -> Result<(), String> {
    let dir = shared_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join("devices.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join("devices.json")).map_err(|e| e.to_string())
}

/// a telepített alkalmazások listája a többi Glass app számára: %LOCALAPPDATA%\Glass\apps.json
#[tauri::command]
fn apps_publish(data: serde_json::Value) -> Result<(), String> {
    let dir = shared_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("apps.json"), serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// Wake-on-LAN „varázscsomag”
#[tauri::command]
fn wake(mac: String) -> Result<(), String> {
    let hex: String = mac.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 12 {
        return Err("Érvénytelen MAC-cím (pl. 1A:2B:3C:4D:5E:6F)".into());
    }
    let bytes: Vec<u8> = (0..6).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
    let mut pkt = vec![0xFFu8; 6];
    for _ in 0..16 {
        pkt.extend_from_slice(&bytes);
    }
    let s = std::net::UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    s.set_broadcast(true).map_err(|e| e.to_string())?;
    for port in [9u16, 7] {
        s.send_to(&pkt, ("255.255.255.255", port)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/* ---------- saját frissítés (ugyanaz a módszer, mint a GlassShare-ben) ---------- */
#[tauri::command]
async fn self_update(app: tauri::AppHandle, url: String, total: u64) -> Result<(), String> {
    check_url(&url)?;
    let a2 = app.clone();
    let r = tauri::async_runtime::spawn_blocking(move || -> Result<PathBuf, String> {
        let exe = clean_path(&std::env::current_exe().map_err(|e| e.to_string())?);
        let dir = exe.parent().ok_or("ismeretlen programmappa")?.to_path_buf();
        let stem = exe.file_stem().map(|s| s.to_string_lossy().to_string()).ok_or("ismeretlen programnév")?;
        let new = dir.join(format!("{stem}.new.exe"));
        let old = dir.join(format!("{stem}.old.exe"));
        download(&a2, "__hub", &url, &new, total)?;
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&exe, &old).map_err(|e| {
            let _ = std::fs::remove_file(&new);
            format!("A régi verziót nem sikerült félretenni: {e}")
        })?;
        if let Err(e) = std::fs::rename(&new, &exe) {
            let _ = std::fs::rename(&old, &exe);
            return Err(format!("Az új verziót nem sikerült a helyére tenni: {e}"));
        }
        Ok(exe)
    })
    .await
    .map_err(|e| e.to_string())??;
    std::process::Command::new(&r)
        .current_dir(r.parent().unwrap_or(Path::new(".")))
        .spawn()
        .map_err(|e| format!("A frissítés feltelepült, de nem indult el: {e}. Indítsd el kézzel."))?;
    app.exit(0);
    Ok(())
}

fn cleanup_old_update() {
    if let Ok(exe) = std::env::current_exe() {
        if let (Some(dir), Some(stem)) = (exe.parent(), exe.file_stem()) {
            let stem = stem.to_string_lossy();
            for f in [format!("{stem}.old.exe"), format!("{stem}.new.exe")] {
                let p = dir.join(f);
                for _ in 0..20 {
                    if !p.exists() || std::fs::remove_file(&p).is_ok() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            }
        }
    }
}

fn main() {
    init_log();
    std::thread::spawn(cleanup_old_update);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // a Windowszal együtt indulva kis méretben kezdünk
            if std::env::args().any(|a| a == "--minimized") {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.minimize();
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info, probe, launch, close_app, install_app, remove_app, open_folder, open_url, shortcut,
            autostart_get, autostart_set, devices_load, devices_save, apps_publish, wake, self_update
        ])
        .run(tauri::generate_context!())
        .expect("GlassHub indítása sikertelen");
}
