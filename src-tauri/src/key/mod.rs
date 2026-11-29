#![allow(dead_code, unused_imports)]
// GlassKey – Tauri (Rust) háttér
// Egy billentyűzet és egér több számítógéphez: a kurzor a képernyő szélén átmegy a másik gépre.
// A motor (gk-core) végzi az elfogást, a visszajátszást, a titkosított kapcsolatot és a vágólapot.


use gk_core::config::Settings;
use gk_core::{Cmd, Emit, Engine};
use serde_json::Value;
use std::sync::{Arc, OnceLock};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager};

/* ---------- napló (%LOCALAPPDATA%\GlassKey\glasskey.log) ---------- */
pub struct FileLog(std::sync::Mutex<Option<std::fs::File>>);
impl log::Log for FileLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        (m.level() <= log::Level::Info && m.target().starts_with("gk_")) || m.level() <= log::Level::Warn && !m.target().starts_with("webrtc")
    }
    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        if let Some(f) = self.0.lock().unwrap().as_mut() {
            use std::io::Write;
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let _ = writeln!(f, "{t} {} [{}] {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}
fn log_dir() -> std::path::PathBuf {
    if let Ok(l) = std::env::var("LOCALAPPDATA") {
        return std::path::PathBuf::from(l).join("GlassKey");
    }
    if cfg!(target_os = "macos") {
        if let Ok(h) = std::env::var("HOME") {
            return std::path::PathBuf::from(h).join("Library/Logs/GlassKey");
        }
    }
    std::env::temp_dir().join("GlassKey")
}
fn init_log() {
    let dir = log_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("glasskey.log");
    if std::fs::metadata(&path).map(|m| m.len() > 2_000_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    let f = std::fs::OpenOptions::new().create(true).append(true).open(path).ok();
    static LOG: OnceLock<FileLog> = OnceLock::new();
    let l = LOG.get_or_init(|| FileLog(std::sync::Mutex::new(f)));
    if log::set_logger(l).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

/* ---------- motor ---------- */
static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static ENGINE: OnceLock<Engine> = OnceLock::new();

fn rt() -> &'static tokio::runtime::Runtime {
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(3).thread_name("gk-net").enable_all().build().expect("tokio"))
}
fn engine() -> &'static Engine {
    ENGINE.get().expect("a motor még nem indult el")
}

pub struct TauriEmit(tauri::AppHandle);
impl Emit for TauriEmit {
    fn emit(&self, event: &str, payload: Value) {
        if event == "gk-approve" {
            // jóváhagyási kérés: az ablak előjön a tálcáról is
            show_main(&self.0);
            if let Some(w) = self.0.get_webview_window("main") {
                let _ = w.request_user_attention(Some(tauri::UserAttentionType::Critical));
            }
        }
        let _ = self.0.emit(event, payload);
    }
}

pub fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[tauri::command]
pub async fn k_state() -> Value {
    rt().spawn(async { engine().snapshot().await }).await.unwrap_or(Value::Null)
}
#[tauri::command]
pub fn k_connect_lan(addr: String) {
    engine().cmd(Cmd::ConnectLan(addr));
}
#[tauri::command]
pub fn k_connect_id(id: String) {
    engine().cmd(Cmd::ConnectId(id));
}
#[tauri::command]
pub fn k_approve(sid: u64, ok: bool) {
    engine().cmd(Cmd::Approve { sid, ok });
}
#[tauri::command]
pub fn k_forget(id: String) {
    engine().cmd(Cmd::Forget(id));
}
#[tauri::command]
pub fn k_set_layout(self_pos: (i32, i32), devices: Vec<(String, Option<(i32, i32)>)>) {
    engine().cmd(Cmd::SetLayout { self_pos, devices });
}
#[tauri::command]
pub fn k_set_settings(settings: Settings) {
    engine().cmd(Cmd::SetSettings(settings));
}

#[derive(serde::Serialize)]
pub struct AppInfo {
    version: String,
    autostart: bool,
    log: String,
}
#[tauri::command]
pub fn k_app_info(app: tauri::AppHandle) -> AppInfo {
    AppInfo { version: app.package_info().version.to_string(), autostart: autostart_get(), log: log_dir().join("glasskey.log").display().to_string() }
}

/* ---------- automatikus indítás bejelentkezéskor ---------- */
// Windows: HKCU\...\Run;  macOS: ~/Library/LaunchAgents/app.glasshub.plist
#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
fn reg(args: &[&str]) -> Option<std::process::Output> {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new("reg.exe");
    c.args(args).creation_flags(0x0800_0000);
    c.output().ok()
}
#[cfg(windows)]
pub fn autostart_get() -> bool {
    reg(&["query", RUN_KEY, "/v", "GlassHub"]).map(|o| o.status.success()).unwrap_or(false)
}
#[cfg(windows)]
pub fn autostart_set(on: bool) -> Result<(), String> {
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let val = format!("\"{}\" --hidden", exe.display());
        reg(&["add", RUN_KEY, "/v", "GlassHub", "/t", "REG_SZ", "/d", &val, "/f"]).ok_or("reg.exe nem indult")?;
    } else {
        reg(&["delete", RUN_KEY, "/v", "GlassHub", "/f"]);
    }
    Ok(())
}
#[cfg(target_os = "macos")]
fn agent_path() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Library/LaunchAgents/app.glasshub.plist")
}
#[cfg(target_os = "macos")]
pub fn autostart_get() -> bool {
    agent_path().exists()
}
#[cfg(target_os = "macos")]
pub fn autostart_set(on: bool) -> Result<(), String> {
    let p = agent_path();
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>app.glasshub</string>
<key>ProgramArguments</key><array><string>{}</string><string>--hidden</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>
"#,
            exe.display()
        );
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        std::fs::write(&p, plist).map_err(|e| e.to_string())?;
    } else {
        let _ = std::fs::remove_file(&p);
    }
    Ok(())
}
#[cfg(not(any(windows, target_os = "macos")))]
pub fn autostart_get() -> bool {
    false
}
#[cfg(not(any(windows, target_os = "macos")))]
pub fn autostart_set(_on: bool) -> Result<(), String> {
    Err("ezen a rendszeren nem támogatott".into())
}
#[tauri::command]
pub fn k_set_autostart(on: bool) -> Result<bool, String> {
    autostart_set(on)?;
    Ok(autostart_get())
}

/// macOS: a Rendszerbeállítások "Kisegítő hozzáférés" oldalának megnyitása
#[tauri::command]
pub fn k_open_permission() {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility").spawn();
    }
}

#[tauri::command]
pub fn k_hide_window(app: tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
}

/// a GlassKey motor leállítása kilépés / frissítés előtt (a kurzorok visszaállításával)
pub fn shutdown() {
    if let Some(e) = ENGINE.get() {
        let _ = rt().block_on(async { tokio::time::timeout(std::time::Duration::from_millis(900), e.shutdown()).await });
    }
    #[cfg(windows)]
    gk_core::win::restore_cursors();
}

/// a motor indítása (a GlassHub setup-jából)
pub fn setup(app: &tauri::App) {
    let platform = gk_core::platform::native();
    let emit: Arc<dyn Emit> = Arc::new(TauriEmit(app.handle().clone()));
    let ver = app.package_info().version.to_string();
    let e = Engine::start(platform, emit, &ver, None, rt().handle());
    let _ = ENGINE.set(e);
}

#[tauri::command]
pub fn k_quit(app: tauri::AppHandle) {
    std::thread::spawn(move || crate::quit_app(&app));
}

/* ---------- frissítés (GitHub Releases) ---------- */
#[tauri::command]
pub async fn k_install_update(app: tauri::AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("https://github.com/") && !url.starts_with("https://objects.githubusercontent.com/") {
        return Err("Csak GitHubról lehet frissíteni".into());
    }
    // macOS-en az .app csomagot a felhasználó cseréli: a letöltést a böngésző végzi
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        std::process::Command::new("open").arg(&url).spawn().map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[allow(unreachable_code)]
    let r = tauri::async_runtime::spawn_blocking(move || do_update(&url)).await.map_err(|e| e.to_string())?;
    match r {
        Ok(exe) => {
            log::info!("frissítés: új verzió indítása: {}", exe.display());
            if let Some(e) = ENGINE.get() {
                let _ = rt().spawn(async { e.shutdown().await }).await;
            }
            #[cfg(windows)]
            gk_core::win::restore_cursors();
            let mut c = std::process::Command::new(&exe);
            c.current_dir(exe.parent().unwrap_or(std::path::Path::new(".")));
            if let Err(e) = c.spawn() {
                return Err(format!("A frissítés feltelepült, de nem sikerült elindítani: {e}. Indítsd el kézzel."));
            }
            app.exit(0);
            Ok(())
        }
        Err(e) => {
            log::warn!("frissítés sikertelen: {e}");
            Err(e)
        }
    }
}

fn do_update(url: &str) -> Result<std::path::PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = std::fs::canonicalize(&exe)
        .map(|p| {
            let s = p.display().to_string();
            std::path::PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
        })
        .unwrap_or(exe);
    let dir = exe.parent().ok_or("ismeretlen programmappa")?.to_path_buf();
    let name = exe.file_name().ok_or("ismeretlen programnév")?.to_string_lossy().to_string();
    let stem = name.trim_end_matches(".exe").trim_end_matches(".EXE").to_string();
    let new_exe = dir.join(format!("{stem}.new.exe"));
    let old_exe = dir.join(format!("{stem}.old.exe"));
    let _ = std::fs::remove_file(&new_exe);
    let mut cmd = std::process::Command::new("curl.exe");
    cmd.args(["-L", "--fail", "--silent", "--show-error", "--retry", "2", "-o"]).arg(&new_exe).arg(url);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().map_err(|e| format!("Letöltés sikertelen (curl.exe): {e}"))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&new_exe);
        return Err(format!("Letöltés sikertelen: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let bytes = std::fs::read(&new_exe).map_err(|e| format!("A letöltött fájl nem olvasható: {e}"))?;
    if bytes.len() < 1_000_000 || &bytes[..2] != b"MZ" {
        let _ = std::fs::remove_file(&new_exe);
        return Err("A letöltött fájl nem érvényes program".into());
    }
    let _ = std::fs::remove_file(&old_exe);
    std::fs::rename(&exe, &old_exe).map_err(|e| {
        let _ = std::fs::remove_file(&new_exe);
        format!("A régi verziót nem sikerült félretenni: {e}")
    })?;
    if let Err(e) = std::fs::rename(&new_exe, &exe) {
        let _ = std::fs::rename(&old_exe, &exe);
        return Err(format!("Az új verziót nem sikerült a helyére tenni: {e}"));
    }
    Ok(exe)
}

fn cleanup_old_update() {
    if let Ok(exe) = std::env::current_exe() {
        if let (Some(dir), Some(name)) = (exe.parent(), exe.file_name()) {
            let stem = name.to_string_lossy().trim_end_matches(".exe").trim_end_matches(".EXE").to_string();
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

