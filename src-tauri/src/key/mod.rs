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
    AppInfo { version: app.package_info().version.to_string(), autostart: autostart_get(), log: crate::hub::hub_dir().join("glasshub.log").display().to_string() }
}

/* ---------- automatikus indítás bejelentkezéskor ---------- */
// Windows: HKCU\...\Run;  macOS: ~/Library/LaunchAgents/app.glasshub.plist
#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
// közvetlen registry hozzáférés (a korábbi reg.exe hívás ~50–100 ms volt, és a fő szálat fogta)
#[cfg(windows)]
pub fn autostart_get() -> bool {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN_KEY).and_then(|k| k.get_value::<String, _>("GlassHub")).is_ok()
}
#[cfg(windows)]
pub fn autostart_set(on: bool) -> Result<(), String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY).map_err(|e| e.to_string())?;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let s = exe.display().to_string();
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
        k.set_value("GlassHub", &format!("\"{s}\" --hidden")).map_err(|e| e.to_string())
    } else {
        match k.delete_value("GlassHub") {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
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
