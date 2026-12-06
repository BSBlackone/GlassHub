#![allow(dead_code, unused_imports)]
// GlassShare – Tauri (Rust) háttér
// Natív motor (gs-native): DXGI rögzítés, hardveres H.264 (Media Foundation), WASAPI hang, saját WebRTC küldő.
// Tartalékként a WebView2 beépített WebRTC-je is használható. A Rust oldal végzi a távvezérlést is.

pub mod input;

use serde::Serialize;
use std::sync::{Arc, OnceLock};
use tauri::Emitter;

/* ---------- natív motor ---------- */
pub struct TauriEmit(tauri::AppHandle);
impl gs_native::Emit for TauriEmit {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        let _ = self.0.emit(event, payload);
    }
}
static ENGINE: OnceLock<Arc<gs_native::Engine>> = OnceLock::new();
fn engine(app: &tauri::AppHandle) -> Arc<gs_native::Engine> {
    ENGINE
        .get_or_init(|| Arc::new(gs_native::Engine::new(crate::rt_handle(), Arc::new(TauriEmit(app.clone())))))
        .clone()
}

#[tauri::command]
pub async fn s_native_start(app: tauri::AppHandle, cfg: gs_native::Config) -> Result<serde_json::Value, String> {
    let eng = engine(&app);
    let mons: Vec<gs_native::MonRect> = input::monitors()
        .into_iter()
        .map(|m| gs_native::MonRect { id: m.id, x: m.rect.x, y: m.rect.y, w: m.rect.w, h: m.rect.h, primary: m.primary })
        .collect();
    log::info!("natív indítás: {:?}, monitorok: {:?}", cfg, mons);
    let r = tauri::async_runtime::spawn_blocking(move || eng.start(cfg, mons)).await.map_err(|e| e.to_string())?;
    match &r {
        Ok(v) => log::info!("natív motor elindult: {v}"),
        Err(e) => log::warn!("natív motor hiba: {e}"),
    }
    r
}
#[tauri::command]
pub async fn s_native_stop(app: tauri::AppHandle) {
    engine(&app).stop().await;
}
#[tauri::command]
pub async fn s_native_offer(app: tauri::AppHandle, viewer: String, ice: Vec<gs_native::IceServer>, mon: u32, restart: bool) -> Result<String, String> {
    engine(&app).offer(viewer, ice, mon, restart).await
}
#[tauri::command]
pub async fn s_native_answer(app: tauri::AppHandle, viewer: String, sdp: String) -> Result<(), String> {
    engine(&app).answer(&viewer, sdp).await
}
#[tauri::command]
pub async fn s_native_candidate(app: tauri::AppHandle, viewer: String, candidate: gs_native::RTCIceCandidateInit) -> Result<(), String> {
    engine(&app).candidate(&viewer, candidate).await
}
#[tauri::command]
pub async fn s_native_close(app: tauri::AppHandle, viewer: String) {
    engine(&app).close(&viewer).await;
}
#[tauri::command]
pub async fn s_native_send(app: tauri::AppHandle, viewer: String, label: String, data: String) -> Result<(), String> {
    engine(&app).send(&viewer, &label, data).await
}
#[tauri::command]
pub async fn s_native_source(app: tauri::AppHandle, viewer: String, mon: u32) -> Result<(), String> {
    engine(&app).set_source(&viewer, mon).await
}
#[tauri::command]
pub async fn s_native_stats(app: tauri::AppHandle, viewer: String) -> Result<serde_json::Value, String> {
    engine(&app).stats(&viewer).await
}
#[tauri::command]
pub async fn s_native_config(app: tauri::AppHandle, bitrate: u32, fps: u32) {
    engine(&app).set_config(bitrate, fps);
}

// a néző mikrofonja (böngészős motorral futó fő gépnél a JS adja át a csomagokat)
#[tauri::command]
pub fn s_mic_packet(data: Vec<u8>) {
    gs_native::mic::push(&data);
}
#[tauri::command]
pub fn s_mic_status() -> serde_json::Value {
    gs_native::mic::status()
}
/// csak a VB-Audio letöltőoldalát nyitjuk meg
#[tauri::command]
pub fn s_open_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://vb-audio.com/") {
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
pub fn s_app_info(app: tauri::AppHandle) -> AppInfo {
    let hostname = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "GlassShare".into());
    AppInfo {
        hostname,
        version: app.package_info().version.to_string(),
        platform: std::env::consts::OS.into(),
    }
}

#[tauri::command]
pub fn s_monitors() -> Vec<input::Monitor> {
    input::monitors()
}

#[tauri::command]
pub fn s_window_rect(hwnd: i64) -> Option<input::Rect> {
    input::window_rect(hwnd)
}

#[tauri::command]
pub fn s_set_target(target: input::Target) {
    input::set_target(target);
}

#[tauri::command]
pub fn s_send_input(ev: input::InputEvent) {
    input::handle(ev);
}

#[tauri::command]
pub fn s_send_inputs(evs: Vec<input::InputEvent>) {
    for ev in evs {
        input::handle(ev);
    }
}

#[tauri::command]
pub fn s_send_input_on(ev: input::InputEvent, target: input::Target) {
    input::handle_on(ev, target);
}

#[tauri::command]
pub fn s_status() -> input::Status {
    input::status()
}

#[tauri::command]
pub fn s_release_all() {
    input::release_all();
}

