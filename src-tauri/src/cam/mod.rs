#![allow(dead_code, unused_imports)]
// GlassCam – Tauri (Rust) háttér
// A telefon képe WebRTC-n érkezik (gc-engine), a "GlassCam" virtuális kamera DLL pedig minden programnak megmutatja.

mod vcam;

use serde::Serialize;
use tauri::Manager;
use std::sync::{Arc, OnceLock};
use tauri::Emitter;

/* ---------- napló (%LOCALAPPDATA%\GlassCam\glasscam.log) ---------- */
pub struct FileLog(std::sync::Mutex<Option<std::fs::File>>);
impl log::Log for FileLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info && !m.target().starts_with("webrtc_ice") && !m.target().starts_with("webrtc_mdns") || m.level() <= log::Level::Warn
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
fn init_log() {
    let dir = std::env::var("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir()).join("GlassCam");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("glasscam.log");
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
pub struct TauriEmit(tauri::AppHandle);
impl gc_engine::Emit for TauriEmit {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        let _ = self.0.emit(event, payload);
    }
}
static ENGINE: OnceLock<Arc<gc_engine::Engine>> = OnceLock::new();
fn engine(app: &tauri::AppHandle) -> Arc<gc_engine::Engine> {
    ENGINE.get_or_init(|| gc_engine::Engine::new(tokio::runtime::Handle::current(), Arc::new(TauriEmit(app.clone())))).clone()
}

#[tauri::command]
pub async fn c_cam_init(app: tauri::AppHandle) -> serde_json::Value {
    let e = engine(&app);
    serde_json::json!({ "shmError": e.shm_error() })
}
#[tauri::command]
pub async fn c_cam_offer(app: tauri::AppHandle, sdp: String, ice: Vec<gc_engine::IceServer>) -> Result<String, String> {
    let r = engine(&app).offer(sdp, ice).await;
    if let Err(e) = &r {
        log::warn!("ajánlat hiba: {e}");
    }
    r
}
#[tauri::command]
pub async fn c_cam_candidate(app: tauri::AppHandle, candidate: gc_engine::RTCIceCandidateInit) -> Result<(), String> {
    engine(&app).candidate(candidate).await
}
#[tauri::command]
pub async fn c_cam_close(app: tauri::AppHandle) {
    engine(&app).close().await;
}
#[tauri::command]
pub async fn c_cam_send(app: tauri::AppHandle, data: String) -> Result<(), String> {
    engine(&app).send(data).await
}
#[tauri::command]
pub fn c_cam_opts(app: tauri::AppHandle, opts: gc_engine::Opts) {
    engine(&app).set_opts(opts);
}
#[tauri::command]
pub fn c_cam_paused(app: tauri::AppHandle, paused: bool) {
    engine(&app).set_paused(paused);
}
/// előnézet nyers bájtként (nincs JSON/base64 átalakítás)
#[tauri::command]
pub fn c_cam_preview(app: tauri::AppHandle, since: u64) -> tauri::ipc::Response {
    tauri::ipc::Response::new(engine(&app).preview(since))
}
#[tauri::command]
pub fn c_pro_config(app: tauri::AppHandle, cfg: gc_engine::fx::ProCfg) {
    engine(&app).set_pro(cfg);
}
#[tauri::command]
pub fn c_pro_frame(app: tauri::AppHandle, since: u64) -> tauri::ipc::Response {
    tauri::ipc::Response::new(engine(&app).pro_frame(since))
}
#[tauri::command]
pub fn c_pro_mask(app: tauri::AppHandle, request: tauri::ipc::Request<'_>) {
    if let tauri::ipc::InvokeBody::Raw(b) = request.body() {
        engine(&app).pro_mask(b);
    }
}
#[tauri::command]
pub async fn c_cam_stats(app: tauri::AppHandle) -> serde_json::Value {
    engine(&app).stats().await
}
#[tauri::command]
pub fn c_mic_status(app: tauri::AppHandle) -> serde_json::Value {
    engine(&app).mic_status()
}
#[tauri::command]
pub fn c_qr(text: String) -> Option<(String, i32)> {
    gc_engine::qr_svg(&text)
}

#[tauri::command]
pub fn c_vcam_status() -> serde_json::Value {
    vcam::status()
}
#[tauri::command]
pub async fn c_vcam_ensure() -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(vcam::ensure_user).await.map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn c_vcam_install_machine() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(vcam::install_machine).await.map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn c_vcam_uninstall() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(vcam::uninstall).await.map_err(|e| e.to_string())?
}

/// csak engedélyezett oldalak nyithatók meg a böngészőben
#[tauri::command]
pub fn c_open_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://vb-audio.com/") && !url.starts_with("https://github.com/") {
        return Err("nem engedélyezett cím".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer.exe").arg(&url).creation_flags(0x0800_0000).spawn().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Serialize)]
pub struct AppInfo {
    hostname: String,
    version: String,
    platform: String,
}
#[tauri::command]
pub fn c_app_info(app: tauri::AppHandle) -> AppInfo {
    let hostname = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "GlassCam".into());
    AppInfo { hostname, version: app.package_info().version.to_string(), platform: std::env::consts::OS.into() }
}

/// Frissítés telepítése: letöltés (Windows beépített curl.exe) a program mellé, majd csere.
#[tauri::command]
pub async fn c_install_update(app: tauri::AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("https://github.com/") && !url.starts_with("https://objects.githubusercontent.com/") {
        return Err("Csak GitHubról lehet frissíteni".into());
    }
    let r = tauri::async_runtime::spawn_blocking(move || do_update(&url)).await.map_err(|e| e.to_string())?;
    match r {
        Ok(exe) => {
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

