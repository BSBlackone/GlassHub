// GlassHub saját parancsai: alap infók, közös címjegyzék, ébresztés, frissítés
#![allow(dead_code)]
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{Emitter, Manager};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn local_dir(name: &str) -> PathBuf {
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(l).join(name);
    }
    if cfg!(target_os = "macos") {
        if let Some(h) = std::env::var_os("HOME") {
            return PathBuf::from(h).join("Library/Application Support").join(name);
        }
    }
    std::env::temp_dir().join(name)
}
pub fn hub_dir() -> PathBuf {
    local_dir("GlassHub")
}
/// a Glass alkalmazások közös adatmappája (címjegyzék stb.)
fn shared_dir() -> PathBuf {
    local_dir("Glass")
}
fn apps_dir() -> PathBuf {
    hub_dir().join("apps")
}
fn hidden(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}
fn clean_path(p: &Path) -> PathBuf {
    let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = p.display().to_string();
    PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
}

/* ---------- alap infók ---------- */
#[derive(Serialize)]
pub struct AppInfo {
    hostname: String,
    version: String,
    apps_dir: String,
    shared_dir: String,
    exe: String,
}
#[tauri::command]
pub fn h_app_info(app: tauri::AppHandle) -> AppInfo {
    AppInfo {
        hostname: std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "GlassHub".into()),
        version: app.package_info().version.to_string(),
        apps_dir: apps_dir().display().to_string(),
        shared_dir: shared_dir().display().to_string(),
        exe: std::env::current_exe().map(|p| clean_path(&p).display().to_string()).unwrap_or_default(),
    }
}

#[tauri::command]
pub fn h_open_folder(path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        let _ = std::fs::create_dir_all(&p);
    }
    #[cfg(target_os = "macos")]
    let mut c = {
        let mut c = std::process::Command::new("open");
        if p.is_file() {
            c.arg("-R");
        }
        c.arg(&p);
        c
    };
    #[cfg(not(target_os = "macos"))]
    let mut c = {
        let mut c = std::process::Command::new("explorer.exe");
        if p.is_file() {
            c.arg(format!("/select,{}", p.display()));
        } else {
            c.arg(&p);
        }
        c
    };
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn h_open_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://github.com/") {
        return Err("nem engedélyezett cím".into());
    }
    open_external(&url)
}

/// cím megnyitása a rendszer alapértelmezett böngészőjében
pub fn open_external(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(url).spawn();
    #[cfg(not(target_os = "macos"))]
    let r = std::process::Command::new("explorer.exe").arg(url).spawn();
    r.map(|_| ()).map_err(|e| e.to_string())
}

/* ---------- közös címjegyzék: %LOCALAPPDATA%\Glass\devices.json ---------- */
#[tauri::command]
pub fn h_devices_load() -> serde_json::Value {
    std::fs::read_to_string(shared_dir().join("devices.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| serde_json::json!({ "version": 1, "devices": [] }))
}
#[tauri::command]
pub fn h_devices_save(data: serde_json::Value) -> Result<(), String> {
    let dir = shared_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join("devices.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join("devices.json")).map_err(|e| e.to_string())
}

/// Wake-on-LAN „varázscsomag”
#[tauri::command]
pub fn h_wake(mac: String) -> Result<(), String> {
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

/* ---------- indítás bejelentkezéskor (a GlassKey megoldása: Windows Run kulcs / macOS LaunchAgent) ---------- */
#[tauri::command]
pub fn h_autostart_get() -> bool {
    crate::key::autostart_get()
}
#[tauri::command]
pub fn h_autostart_set(on: bool) -> Result<bool, String> {
    crate::key::autostart_set(on)?;
    Ok(crate::key::autostart_get())
}

/// bezárás gombra: tálcára (alapértelmezés) vagy kilépés
pub static CLOSE_TO_TRAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
#[tauri::command]
pub fn h_set_close_to_tray(on: bool) {
    CLOSE_TO_TRAY.store(on, std::sync::atomic::Ordering::Relaxed);
}
#[tauri::command]
pub fn h_quit(app: tauri::AppHandle) {
    std::thread::spawn(move || crate::quit_app(&app));
}
#[tauri::command]
pub fn h_hide(app: tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
}

/* ---------- saját frissítés GitHub Releases-ből ---------- */
fn check_url(url: &str) -> Result<(), String> {
    if url.starts_with("https://github.com/") || url.starts_with("https://objects.githubusercontent.com/") {
        Ok(())
    } else {
        Err("Csak GitHubról lehet letölteni".into())
    }
}

/// letöltés a Windows beépített curl.exe-jével, haladás „hub-dl” eseményekkel
fn download(app: &tauri::AppHandle, ev: &str, url: &str, dest: &Path, total: u64) -> Result<(), String> {
    let _ = std::fs::remove_file(dest);
    let mut cmd = std::process::Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    cmd.args(["-L", "--fail", "--silent", "--show-error", "--retry", "2", "-o"]).arg(dest).arg(url);
    cmd.stderr(std::process::Stdio::piped()).stdout(std::process::Stdio::null());
    let mut child = hidden(&mut cmd).spawn().map_err(|e| format!("Letöltés sikertelen (curl): {e}"))?;
    loop {
        let got = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
        let _ = app.emit(ev, serde_json::json!({ "got": got, "total": total }));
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
    if !ok || &head != b"MZ" || len < 1_000_000 {
        let _ = std::fs::remove_file(dest);
        return Err("A letöltött fájl nem érvényes program".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn h_self_update(app: tauri::AppHandle, url: String, total: u64) -> Result<(), String> {
    check_url(&url)?;
    // macOS-en az .app csomagot a felhasználó cseréli: a letöltést a böngésző végzi
    if cfg!(target_os = "macos") {
        return open_external(&url);
    }
    let a2 = app.clone();
    // (program helye, új fájl – ha a cserét csak kilépés után lehet elvégezni)
    let (exe, deferred) = tauri::async_runtime::spawn_blocking(move || -> Result<(PathBuf, Option<PathBuf>), String> {
        let exe = clean_path(&std::env::current_exe().map_err(|e| e.to_string())?);
        let dir = exe.parent().ok_or("ismeretlen programmappa")?.to_path_buf();
        let stem = exe.file_stem().map(|s| s.to_string_lossy().to_string()).ok_or("ismeretlen programnév")?;
        let new = dir.join(format!("{stem}.new.exe"));
        let old = dir.join(format!("{stem}.old.exe"));
        log::info!("frissítés: {url} → {}", new.display());
        download(&a2, "hub-dl", &url, &new, total)?;
        let _ = std::fs::remove_file(&old);
        if let Err(e) = std::fs::rename(&exe, &old) {
            // a futó programfájlt valami fogja (pl. vírusirtó, vagy közben kicserélték):
            // a cserét a kilépés után egy kis segédparancs végzi el
            log::warn!("a régi verzió nem tehető félre ({e}), csere kilépés után");
            return Ok((exe, Some(new)));
        }
        if let Err(e) = std::fs::rename(&new, &exe) {
            let _ = std::fs::rename(&old, &exe);
            return Err(format!("Az új verziót nem sikerült a helyére tenni: {e}"));
        }
        Ok((exe, None))
    })
    .await
    .map_err(|e| e.to_string())??;
    crate::shutdown_all();
    if let Some(new) = deferred {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let q = |p: &Path| format!("\"{}\"", p.display());
            // ~2 mp várakozás (amíg ez a példány kilép), csere, majd az új verzió indítása
            let script = format!("ping -n 3 127.0.0.1 >nul & move /Y {} {} >nul & start \"\" {}", q(&new), q(&exe), q(&exe));
            std::process::Command::new("cmd")
                .raw_arg(format!("/C {script}"))
                .current_dir(exe.parent().unwrap_or(Path::new(".")))
                .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
                .spawn()
                .map_err(|e| format!("A frissítés letöltődött, de a csere nem indult el: {e}"))?;
        }
        #[cfg(not(windows))]
        let _ = new;
        app.exit(0);
        return Ok(());
    }
    // az új példány megvárja, amíg ez kilép (--wait-pid), és csak utána veszi át az egypéldányos zárat
    std::process::Command::new(&exe)
        .args(["--wait-pid", &std::process::id().to_string()])
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .spawn()
        .map_err(|e| format!("A frissítés feltelepült, de nem indult el: {e}. Indítsd el kézzel."))?;
    app.exit(0);
    Ok(())
}

pub fn cleanup_old_update() {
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

/* ---------- glasshub:// linkek (GlassBrowser YouTube letöltés gomb) ---------- */
fn query_param(q: &str, key: &str) -> Option<String> {
    q.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == key).then(|| percent_encoding::percent_decode_str(&v.replace('+', " ")).decode_utf8_lossy().to_string())
    })
}
const QUALITIES: [&str; 10] = ["best", "2160", "1440", "1080", "720", "480", "360", "mp3", "m4a", "wav"];
fn is_youtube(u: &str) -> bool {
    let rest = match u.strip_prefix("https://") {
        Some(r) => r,
        None => return false,
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    matches!(host, "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtu.be")
}
/// glasshub://download?url=…&q=1080  ·  glasshub://open
pub fn handle_link(app: &tauri::AppHandle, link: &str) {
    let Some(rest) = link.strip_prefix("glasshub://") else { return };
    // ugyanaz a link rövid időn belül kétszer (Windowson a single-instance ÉS a deep-link
    // bővítmény is átadhatja ugyanazt) → csak egyszer dolgozzuk fel, különben duplán indul a letöltés
    {
        use std::sync::Mutex;
        use std::time::Instant;
        static LAST: Mutex<Option<(String, Instant)>> = Mutex::new(None);
        let mut g = LAST.lock().unwrap();
        if let Some((prev, t)) = g.as_ref() {
            if prev == link && t.elapsed() < std::time::Duration::from_secs(3) {
                log::info!("glasshub link: duplikátum kihagyva");
                return;
            }
        }
        *g = Some((link.to_string(), Instant::now()));
    }
    let (action, query) = rest.split_once('?').unwrap_or((rest, ""));
    let action = action.trim_end_matches('/');
    log::info!("glasshub link: {action}");
    crate::key::show_main(app);
    match action {
        "download" => {
            let Some(url) = query_param(query, "url") else { return };
            if !is_youtube(&url) {
                log::warn!("glasshub link: nem YouTube cím, elutasítva");
                return;
            }
            let q = query_param(query, "q").filter(|q| QUALITIES.contains(&q.as_str())).unwrap_or_else(|| "1080".into());
            let _ = app.emit("gh-open", serde_json::json!({ "to": "download" }));
            crate::download::add_from_link(app.clone(), url, q);
        }
        _ => {}
    }
}

/* ---------- GlassBrowser: állapot, indítás, telepítés / frissítés ---------- */
#[derive(Serialize)]
pub struct BrowserInfo {
    installed: bool,
    version: Option<String>,
    exe: Option<String>,
}
fn browser_exe() -> Option<(PathBuf, Option<String>)> {
    // a böngésző minden induláskor megírja: %LOCALAPPDATA%\Glass\browser.json
    if let Ok(b) = std::fs::read(shared_dir().join("browser.json")) {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) {
            if let Some(e) = v["exe"].as_str() {
                let p = PathBuf::from(e);
                if p.exists() {
                    return Some((p, v["version"].as_str().map(String::from)));
                }
            }
        }
    }
    // alapértelmezett telepítési hely (még sosem futott)
    let p = if cfg!(windows) { local_dir("Programs").join("GlassBrowser").join("GlassBrowser.exe") } else { PathBuf::from("/Applications/GlassBrowser.app") };
    p.exists().then_some((p, None))
}
#[tauri::command]
pub fn h_browser_status() -> BrowserInfo {
    match browser_exe() {
        Some((p, v)) => BrowserInfo { installed: true, version: v, exe: Some(p.display().to_string()) },
        None => BrowserInfo { installed: false, version: None, exe: None },
    }
}
fn launch_browser(args: &[&str]) -> Result<(), String> {
    let (exe, _) = browser_exe().ok_or("A GlassBrowser nincs telepítve")?;
    if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg("-a").arg(&exe);
        if !args.is_empty() {
            c.arg("--args").args(args);
        }
        c.spawn().map_err(|e| e.to_string())?;
    } else {
        std::process::Command::new(&exe).args(args).current_dir(exe.parent().unwrap_or(Path::new("."))).spawn().map_err(|e| format!("A GlassBrowser nem indult el: {e}"))?;
    }
    Ok(())
}
#[tauri::command]
pub fn h_browser_open() -> Result<(), String> {
    launch_browser(&[])
}
/// a legújabb kiadás telepítője a GitHubról (BSBlackone/GlassBrowser) – csendes telepítés, majd indítás
#[tauri::command]
pub async fn h_browser_install(app: tauri::AppHandle, url: String, total: u64) -> Result<(), String> {
    check_url(&url)?;
    if cfg!(target_os = "macos") {
        return open_external(&url);
    }
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let dir = hub_dir().join("browser-setup");
        let _ = std::fs::create_dir_all(&dir);
        let setup = dir.join("GlassBrowser-Setup.exe");
        log::info!("GlassBrowser telepítő: {url}");
        download(&app, "browser-dl", &url, &setup, total)?;
        let _ = app.emit("browser-dl", serde_json::json!({ "got": total, "total": total, "phase": "install" }));
        // a futó böngészőt a telepítő maga zárja be; /S = csendes, felhasználónkénti telepítés
        let st = hidden(&mut std::process::Command::new(&setup)).arg("/S").status().map_err(|e| format!("A telepítő nem indult el: {e}"))?;
        let _ = std::fs::remove_file(&setup);
        if !st.success() {
            return Err(format!("A telepítés sikertelen (kód: {:?})", st.code()));
        }
        std::thread::sleep(std::time::Duration::from_millis(800));
        launch_browser(&[])
    })
    .await
    .map_err(|e| e.to_string())?
}

/* ---------- Start menü parancsikon (a hordozható exe így látszik a Windows keresőben) ---------- */
/// Ha még nincs, vagy az exe máshová került / új verzió jött, létrehozza a
/// %APPDATA%\Microsoft\Windows\Start Menu\Programs\GlassHub.lnk parancsikont,
/// és frissíti a Windows ikongyorsítótárát, hogy az új ikon azonnal látszódjon.
pub fn ensure_start_menu(version: &str) {
    #[cfg(windows)]
    {
        let Ok(exe) = std::env::current_exe() else { return };
        let exe = clean_path(&exe);
        // fejlesztői build (target\debug|release) ne kerüljön a Start menübe
        let s = exe.display().to_string().to_lowercase();
        if s.contains("\\target\\debug\\") || s.contains("\\target\\release\\") {
            return;
        }
        let Some(appdata) = std::env::var_os("APPDATA") else { return };
        let lnk = PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\GlassHub.lnk");
        let marker = hub_dir().join("startmenu.txt");
        let want = format!("{}|{}", exe.display(), version);
        if lnk.exists() && std::fs::read_to_string(&marker).ok().as_deref() == Some(want.as_str()) {
            return;
        }
        let q = |p: &Path| p.display().to_string().replace('\'', "''");
        let dir = exe.parent().map(|d| d.to_path_buf()).unwrap_or_default();
        let script = format!(
            "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{lnk}');$s.TargetPath='{exe}';$s.WorkingDirectory='{dir}';$s.IconLocation='{exe},0';$s.Description='GlassHub - a Glass alkalmazások egy helyen';$s.Save();try{{Start-Process -WindowStyle Hidden ie4uinit.exe -ArgumentList '-show'}}catch{{}}",
            lnk = q(&lnk),
            exe = q(&exe),
            dir = q(&dir)
        );
        match crate::winutil::powershell(&script) {
            Ok(_) => {
                let _ = std::fs::create_dir_all(hub_dir());
                let _ = std::fs::write(&marker, want);
            }
            Err(e) => log::warn!("Start menü parancsikon: {e}"),
        }
    }
    #[cfg(not(windows))]
    let _ = version;
}
