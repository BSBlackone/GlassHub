#![allow(dead_code, unused_imports)]
// GlassCam – Tauri (Rust) háttér
// A telefon képe WebRTC-n érkezik (gc-engine), a "GlassCam" virtuális kamera DLL pedig minden programnak megmutatja.

mod vcam;

use serde::Serialize;
use tauri::Manager;
use std::sync::{Arc, OnceLock};
use tauri::Emitter;

/* ---------- motor ---------- */
pub struct TauriEmit(tauri::AppHandle);
impl gc_engine::Emit for TauriEmit {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        let _ = self.0.emit(event, payload);
    }
}
static ENGINE: OnceLock<Arc<gc_engine::Engine>> = OnceLock::new();
fn engine(app: &tauri::AppHandle) -> Arc<gc_engine::Engine> {
    ENGINE.get_or_init(|| gc_engine::Engine::new(crate::rt_handle(), Arc::new(TauriEmit(app.clone())))).clone()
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
// a képkockás parancsok aszinkronok: másodpercenként ~30-szor jönnek, ne a fő (ablak) szálon fussanak
#[tauri::command]
pub async fn c_cam_preview(app: tauri::AppHandle, since: u64) -> tauri::ipc::Response {
    tauri::ipc::Response::new(engine(&app).preview(since))
}
#[tauri::command]
pub fn c_pro_config(app: tauri::AppHandle, cfg: gc_engine::fx::ProCfg) {
    engine(&app).set_pro(cfg);
}
#[tauri::command]
pub async fn c_pro_frame(app: tauri::AppHandle, since: u64) -> tauri::ipc::Response {
    tauri::ipc::Response::new(engine(&app).pro_frame(since))
}
#[tauri::command]
pub async fn c_pro_mask(app: tauri::AppHandle, request: tauri::ipc::Request<'_>) -> Result<(), String> {
    if let tauri::ipc::InvokeBody::Raw(b) = request.body() {
        engine(&app).pro_mask(b);
    }
    Ok(())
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
