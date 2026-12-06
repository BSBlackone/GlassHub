#![allow(dead_code, unused_imports)]
// GlassDownload – Tauri (Rust) háttér: gyorsított letöltéskezelő

mod engine;
mod video;

use engine::{AddReq, Mgr, Settings};
use serde::Serialize;
use std::sync::{Arc, OnceLock};
use tauri::Emitter;

static MGR: OnceLock<Arc<Mgr>> = OnceLock::new();
fn mgr() -> Arc<Mgr> {
    MGR.get().expect("motor").clone()
}

#[derive(Serialize)]
pub struct State {
    snapshot: engine::Snapshot,
    settings: Settings,
}

#[tauri::command]
pub fn d_get_state() -> State {
    let m = mgr();
    State { snapshot: m.snapshot(), settings: m.settings() }
}
#[tauri::command]
pub fn d_set_settings(settings: Settings) {
    mgr().set_settings(settings);
}
#[tauri::command]
pub async fn d_probe(url: String) -> Result<engine::Probe, String> {
    mgr().probe(url.trim()).await
}
#[tauri::command]
pub fn d_add_download(req: AddReq) -> Result<engine::Item, String> {
    mgr().add(req)
}
#[tauri::command]
pub fn d_pause(id: u64) {
    mgr().pause(id);
}
#[tauri::command]
pub fn d_resume(id: u64) {
    mgr().resume(id);
}
#[tauri::command]
pub fn d_pause_all() {
    mgr().pause_all();
}
#[tauri::command]
pub fn d_resume_all() {
    mgr().resume_all();
}
#[tauri::command]
pub fn d_remove(id: u64, delete_file: bool) {
    mgr().remove(id, delete_file);
}
#[tauri::command]
pub fn d_clear_done() {
    mgr().clear_done();
}
#[tauri::command]
pub fn d_reschedule(id: u64, at: Option<i64>) {
    mgr().reschedule(id, at);
}
#[tauri::command]
pub async fn d_video_info(url: String, playlist: bool) -> Result<video::VideoInfo, String> {
    video::info(&mgr(), url.trim(), playlist).await
}
#[tauri::command]
pub async fn d_spotify_info(url: String) -> Result<video::SpotifyInfo, String> {
    video::spotify_info(&mgr(), url.trim()).await
}
#[tauri::command]
pub async fn d_tools_status() -> video::ToolsStatus {
    video::status().await
}
#[tauri::command]
pub async fn d_install_tools() -> Result<video::ToolsStatus, String> {
    let m = mgr();
    video::ensure_ytdlp(&m, None).await?;
    video::ensure_ffmpeg(&m, None).await?;
    Ok(video::status().await)
}
#[tauri::command]
pub async fn d_update_ytdlp() -> Result<String, String> {
    video::update_ytdlp(&mgr()).await
}

/// fájl megnyitása vagy megmutatása a mappában (Intéző)
#[tauri::command]
pub fn d_open_item(id: u64, folder: bool) -> Result<(), String> {
    let it = mgr().item(id).ok_or("nincs ilyen elem")?;
    let path = it.path.clone().unwrap_or_else(|| engine::part_path(&it).display().to_string());
    open_path(&path, folder || it.status != engine::Status::Done, &it.dir)
}

/// kész letöltés átadása a GlassSplitternek (sávszétbontás): a fájlt behozzuk a splitter mappába,
/// átváltunk a Splitter fülre, és jelezzük neki, hogy nyissa meg új projektként
#[tauri::command]
pub fn d_to_splitter(app: tauri::AppHandle, id: u64) -> Result<(), String> {
    let it = mgr().item(id).ok_or("nincs ilyen elem")?;
    if it.status != engine::Status::Done {
        return Err("a letöltés még nem készült el".into());
    }
    let path = it.path.clone().ok_or("nincs fájl")?;
    let (rel, name) = crate::splitter::stage_import(std::path::Path::new(&path))?;
    let _ = app.emit("gh-open", serde_json::json!({ "to": "splitter" }));
    let _ = app.emit("gh-splitter-import", serde_json::json!({ "rel": rel, "name": name }));
    Ok(())
}
#[tauri::command]
pub fn d_open_dir(path: String) -> Result<(), String> {
    let _ = std::fs::create_dir_all(&path);
    open_path(&path, false, &path)
}

fn open_path(path: &str, select: bool, dir: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let p = std::path::Path::new(path);
        let mut c = std::process::Command::new("explorer.exe");
        if select && p.exists() {
            c.raw_arg(format!("/select,\"{}\"", path));
        } else if select || !p.exists() {
            c.arg(dir);
        } else {
            c.arg(path);
        }
        c.creation_flags(0x0800_0000).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    {
        let _ = (path, select, dir);
    }
    Ok(())
}

#[tauri::command]
pub async fn d_pick_dir(app: tauri::AppHandle, current: Option<String>) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut d = app.dialog().file().set_title("Letöltési mappa kiválasztása");
    if let Some(c) = current.filter(|c| std::path::Path::new(c).is_dir()) {
        d = d.set_directory(c);
    }
    let r = tauri::async_runtime::spawn_blocking(move || d.blocking_pick_folder()).await.ok().flatten();
    r.and_then(|p| p.into_path().ok()).map(|p| p.display().to_string())
}

#[derive(Serialize)]
pub struct AppInfo {
    version: String,
    data_dir: String,
}
#[tauri::command]
pub fn d_app_info(app: tauri::AppHandle) -> AppInfo {
    AppInfo { version: app.package_info().version.to_string(), data_dir: engine::data_dir().display().to_string() }
}

/// "ha minden kész": alvó állapot vagy leállítás
pub fn power_action(action: &str) {
    log::info!("minden letöltés kész, művelet: {action}");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = match action {
            "shutdown" => {
                let mut c = std::process::Command::new("shutdown.exe");
                c.args(["/s", "/t", "60", "/c", "A GlassDownload befejezte a letöltéseket. Megszakítás: shutdown /a"]);
                c
            }
            "sleep" => {
                let mut c = std::process::Command::new("rundll32.exe");
                c.args(["powrprof.dll,SetSuspendState", "0,1,0"]);
                c
            }
            _ => return,
        };
        let _ = c.creation_flags(0x0800_0000).spawn();
    }
}
#[tauri::command]
pub fn d_cancel_shutdown() {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("shutdown.exe").arg("/a").creation_flags(0x0800_0000).spawn();
    }
}

/// a letöltéskezelő indítása (a GlassHub setup-jából)
pub fn setup(app: &tauri::App) {
    let h = app.handle().clone();
    let emit: engine::EmitFn = Box::new(move |name, v| {
        let _ = h.emit(name, v);
    });
    let rt = tauri::async_runtime::handle().inner().clone();
    let _ = MGR.set(Mgr::new(emit, rt));
}
/// kilépés előtt: a futó letöltések szüneteltetése (a félkész fájl megmarad, később folytatható)
pub fn shutdown() {
    if let Some(m) = MGR.get() {
        m.pause_all();
    }
}

/// YouTube videóazonosító (watch?v=…, youtu.be/…, /shorts/…, /live/…) a bélyegképhez
fn youtube_id(url: &str) -> Option<String> {
    let after = |pat: &str| url.split(pat).nth(1).map(|s| s.to_string());
    let raw = url
        .split(['?', '&'])
        .find_map(|kv| kv.strip_prefix("v=").map(String::from))
        .or_else(|| after("youtu.be/"))
        .or_else(|| after("/shorts/"))
        .or_else(|| after("/live/"))?;
    let id: String = raw.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    (id.len() >= 6).then_some(id)
}

/// GlassBrowser YouTube gomb: glasshub://download?url=…&q=… → videó letöltés felvétele
/// (a videós eszközöket szükség esetén előbb letölti)
pub fn add_from_link(app: tauri::AppHandle, url: String, quality: String) {
    tauri::async_runtime::spawn(async move {
        let m = mgr();
        // a yt-dlp / FFmpeg letöltését a letöltés maga végzi, haladásjelzéssel – így az elem azonnal
        // megjelenik a listában (korábban az első linknél percekig nem történt látszólag semmi)
        let id = youtube_id(&url);
        let req = AddReq {
            url: url.clone(),
            name: None,
            dir: None,
            conns: None,
            schedule_at: None,
            paused: false,
            video: Some(engine::VideoOpts { quality, playlist: false, thumb: id.map(|i| format!("https://i.ytimg.com/vi/{i}/hqdefault.jpg")), search: None, meta: None }),
            size: None,
        };
        match m.add(req) {
            Ok(_) => log::info!("glasshub link: letöltés felvéve: {url}"),
            Err(e) => {
                log::warn!("glasshub link: {e}");
                let _ = app.emit("gh-alert", serde_json::json!({ "text": format!("A letöltés nem indult el: {e}") }));
            }
        }
    });
}
