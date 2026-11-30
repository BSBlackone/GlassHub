// Közös segédek az új részekhez (Status, FPS, Library, Cleaner, Driver, Lights):
// rejtett folyamatindítás, PowerShell, rendszergazdai (UAC) futtatás, letöltés, JSON tároló.
#![allow(dead_code)]
use std::path::{Path, PathBuf};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// a Glass alkalmazások közös adatmappája: %LOCALAPPDATA%\Glass\<name>
pub fn glass_dir(name: &str) -> PathBuf {
    crate::hub::local_dir("Glass").join(name)
}
/// letöltött segédprogramok (PresentMon, OpenRGB): %LOCALAPPDATA%\Glass\tools
pub fn tools_dir() -> PathBuf {
    glass_dir("tools")
}

pub fn hidden(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/* ---------- JSON tároló ---------- */
pub fn load_json<T: serde::de::DeserializeOwned + Default>(p: &Path) -> T {
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
pub fn save_json<T: serde::Serialize>(p: &Path, v: &T) -> Result<(), String> {
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, p).map_err(|e| e.to_string())
}

/* ---------- base64 (a PowerShell -EncodedCommand-hoz) ---------- */
pub fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}
fn ps_encoded(script: &str) -> String {
    let full = format!("$ProgressPreference='SilentlyContinue';$ErrorActionPreference='Continue';[Console]::OutputEncoding=[Text.Encoding]::UTF8;\n{script}");
    let bytes: Vec<u8> = full.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    b64(&bytes)
}
/// PowerShell szöveg idézése egyszeres idézőjelek közé
pub fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// PowerShell parancs futtatása rejtve, a kimenete (UTF-8) visszajön
pub fn powershell(script: &str) -> Result<String, String> {
    let out = hidden(std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &ps_encoded(script)]))
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("PowerShell nem indítható: {e}"))?;
    let so = String::from_utf8_lossy(&out.stdout).trim_start_matches('\u{feff}').to_string();
    if !out.status.success() && so.trim().is_empty() {
        return Err(String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("PowerShell hiba").to_string());
    }
    Ok(so)
}

/// rendszergazdaként (UAC) futtat egy PowerShell szkriptet és megvárja; a kilépési kódot adja
pub fn powershell_admin(script: &str, wait: bool) -> Result<u32, String> {
    let args = format!("-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -EncodedCommand {}", ps_encoded(script));
    run_elevated("powershell.exe", &args, wait)
}

/// a futó GlassHub rendszergazdaként fut-e
pub fn is_elevated() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
        use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut tok: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) == 0 {
            return false;
        }
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(tok, TokenElevation, &mut e as *mut _ as *mut _, std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut len);
        CloseHandle(tok);
        ok != 0 && e.TokenIsElevated != 0
    }
    #[cfg(not(windows))]
    false
}

/// program indítása rendszergazdaként (UAC ablak). wait: megvárja és a kilépési kódot adja.
pub fn run_elevated(exe: &str, args: &str, wait: bool) -> Result<u32, String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
        use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
        use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
        let w = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (verb, file, params) = (w("runas"), w(exe), w(args));
        let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
        sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        sei.lpVerb = verb.as_ptr();
        sei.lpFile = file.as_ptr();
        sei.lpParameters = params.as_ptr();
        sei.nShow = SW_HIDE;
        if ShellExecuteExW(&mut sei) == 0 {
            let e = GetLastError();
            return Err(if e == 1223 { "a rendszergazdai engedélyt elutasítottad".into() } else { format!("nem indítható rendszergazdaként (hiba {e})") });
        }
        let mut code = 0u32;
        if !sei.hProcess.is_null() {
            if wait {
                WaitForSingleObject(sei.hProcess, INFINITE);
                GetExitCodeProcess(sei.hProcess, &mut code);
            }
            CloseHandle(sei.hProcess);
        }
        Ok(code)
    }
    #[cfg(not(windows))]
    {
        let _ = (exe, args, wait);
        Err("csak Windowson".into())
    }
}

/// a GlassHub önmagát indítja rendszergazdaként egy belső feladatra (--gh-elevated <feladat> <eredményfájl> <adat>)
/// és visszaadja az eredményfájl tartalmát (JSON)
pub fn self_elevated(task: &str, data: &serde_json::Value) -> Result<serde_json::Value, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = std::env::temp_dir().join("GlassHub");
    let _ = std::fs::create_dir_all(&dir);
    let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let inp = dir.join(format!("elev-{id}.in.json"));
    let out = dir.join(format!("elev-{id}.out.json"));
    std::fs::write(&inp, data.to_string()).map_err(|e| e.to_string())?;
    let args = format!("--gh-elevated {task} \"{}\" \"{}\"", inp.display(), out.display());
    let r = run_elevated(&exe.display().to_string(), &args, true);
    let _ = std::fs::remove_file(&inp);
    r?;
    let res = std::fs::read(&out).map_err(|_| "a rendszergazdai feladat nem adott eredményt".to_string())?;
    let _ = std::fs::remove_file(&out);
    serde_json::from_slice(&res).map_err(|e| e.to_string())
}

/// main() elején: ha rendszergazdai belső feladatra indítottak, elvégzi és kilép
pub fn maybe_run_elevated_task() {
    let args: Vec<String> = std::env::args().collect();
    let Some(i) = args.iter().position(|a| a == "--gh-elevated") else { return };
    let (Some(task), Some(inp), Some(out)) = (args.get(i + 1), args.get(i + 2), args.get(i + 3)) else { std::process::exit(2) };
    let data: serde_json::Value = std::fs::read(inp).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let res = match task.as_str() {
        "clean" => crate::cleaner::elevated_clean(&data),
        "startup" => crate::cleaner::elevated_startup(&data),
        _ => serde_json::json!({ "error": "ismeretlen feladat" }),
    };
    let _ = std::fs::write(out, res.to_string());
    std::process::exit(0);
}

/* ---------- letöltés folyamatjelzéssel ---------- */
pub async fn download(app: &tauri::AppHandle, event: &str, url: &str, dest: &Path) -> Result<(), String> {
    use futures_util::StreamExt;
    use std::io::Write;
    use tauri::Emitter;
    let client = reqwest::Client::builder().user_agent("GlassHub").build().map_err(|e| e.to_string())?;
    let resp = client.get(url).send().await.map_err(|e| format!("letöltési hiba: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("letöltési hiba: HTTP {}", resp.status().as_u16()));
    }
    let total = resp.content_length().unwrap_or(0);
    if let Some(d) = dest.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let part = dest.with_extension("part");
    let mut f = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut got = 0u64;
    let mut stream = resp.bytes_stream();
    let mut last = std::time::Instant::now();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("letöltési hiba: {e}"))?;
        f.write_all(&chunk).map_err(|e| e.to_string())?;
        got += chunk.len() as u64;
        if last.elapsed().as_millis() > 150 {
            last = std::time::Instant::now();
            let _ = app.emit(event, serde_json::json!({ "got": got, "total": total }));
        }
    }
    drop(f);
    let _ = app.emit(event, serde_json::json!({ "got": got, "total": total, "done": true }));
    if total > 0 && got != total {
        let _ = std::fs::remove_file(&part);
        return Err("hiányos letöltés – próbáld újra".into());
    }
    let _ = std::fs::remove_file(dest);
    std::fs::rename(&part, dest).map_err(|e| e.to_string())
}

/// GitHub/Codeberg kiadás-lista lekérése (JSON)
pub async fn get_json(url: &str) -> Result<serde_json::Value, String> {
    let client = reqwest::Client::builder().user_agent("GlassHub").timeout(std::time::Duration::from_secs(20)).build().map_err(|e| e.to_string())?;
    let r = client.get(url).header("Accept", "application/json").send().await.map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("HTTP {}", r.status().as_u16()));
    }
    let t = r.text().await.map_err(|e| e.to_string())?;
    serde_json::from_str(&t).map_err(|e| e.to_string())
}

/// fájl vagy mappa megnyitása a rendszer alapértelmezett programjával
pub fn open_path(p: &str) -> Result<(), String> {
    #[cfg(windows)]
    let r = hidden(std::process::Command::new("explorer.exe").arg(p)).spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(p).spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(p).spawn();
    r.map(|_| ()).map_err(|e| e.to_string())
}

/// egy mappa mérete és fájlszáma (szimbolikus linkek követése nélkül)
pub fn dir_size(p: &Path, min_age_secs: u64) -> (u64, u64) {
    let mut size = 0u64;
    let mut count = 0u64;
    let now = std::time::SystemTime::now();
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(e.path());
            } else if let Ok(m) = e.metadata() {
                if min_age_secs > 0 {
                    let age = m.modified().ok().and_then(|t| now.duration_since(t).ok()).map(|d| d.as_secs()).unwrap_or(u64::MAX);
                    if age < min_age_secs {
                        continue;
                    }
                }
                size += m.len();
                count += 1;
            }
        }
    }
    (size, count)
}

/* ---------- fájl/mappa választó ---------- */
pub async fn pick_file(app: &tauri::AppHandle, title: &str, exts: &[&str]) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut d = app.dialog().file().set_title(title);
    if !exts.is_empty() {
        d = d.add_filter("Programok", exts);
    }
    tauri::async_runtime::spawn_blocking(move || d.blocking_pick_file()).await.ok().flatten().and_then(|p| p.into_path().ok()).map(|p| p.display().to_string())
}
pub async fn pick_folder(app: &tauri::AppHandle, title: &str) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let d = app.dialog().file().set_title(title);
    tauri::async_runtime::spawn_blocking(move || d.blocking_pick_folder()).await.ok().flatten().and_then(|p| p.into_path().ok()).map(|p| p.display().to_string())
}
