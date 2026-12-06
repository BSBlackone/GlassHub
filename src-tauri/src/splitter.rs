// GlassHub Splitter: projektek (eredeti dal + sávok), beállítások és a mesterséges intelligencia modellek tárolása
// Helye: %LOCALAPPDATA%\Glass\splitter (macOS: ~/Library/Application Support/Glass/splitter)
//   store/<kulcs>.dat         – a felület adatai (saját kulcs, projektlista, Yjs állapotok)
//   projects/<azonosító>/...  – a projektek hangfájljai (WAV)
//   models/<név>.onnx         – a letöltött sávbontó modellek
// A felület a fájlokat a "gsplit" saját protokollon olvassa (lejátszás, modell betöltés),
// írni nyers bájtokkal (fejlécben az útvonal) tud.
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Emitter;

static CANCEL_DL: AtomicBool = AtomicBool::new(false);

pub fn base() -> PathBuf {
    crate::hub::local_dir("Glass").join("splitter")
}

/// relatív útvonal ellenőrzése: csak a splitter mappán belül, egyszerű nevekkel
fn rel(p: &str) -> Result<PathBuf, String> {
    let p = p.trim_matches('/');
    if p.is_empty() || p.len() > 400 {
        return Err("érvénytelen útvonal".into());
    }
    let mut out = base();
    let parts: Vec<&str> = p.split('/').collect();
    if parts.len() > 5 {
        return Err("érvénytelen útvonal".into());
    }
    for s in parts {
        if s.is_empty() || s.len() > 120 || s.starts_with('.') || !s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) {
            return Err("érvénytelen útvonal".into());
        }
        out.push(s);
    }
    Ok(out)
}

/// külső fájl (pl. GlassDownload) behozatala a splitter mappába átmeneti néven; (rel_út, eredeti_név)
pub fn stage_import(src: &Path) -> Result<(String, String), String> {
    if !src.is_file() {
        return Err("a fájl nem található".into());
    }
    let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("audio").to_string();
    let ext: String = src.extension().and_then(|e| e.to_str()).unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric()).take(5).collect();
    let ext = if ext.is_empty() { "audio".to_string() } else { ext.to_lowercase() };
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let relp = format!("import/{stamp:x}.{ext}");
    let dest = rel(&relp)?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::copy(src, &dest).map_err(|e| e.to_string())?;
    Ok((relp, name))
}

fn store_path(key: &str) -> Result<PathBuf, String> {
    if key.is_empty() || key.len() > 160 || key.starts_with('.') || !key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) {
        return Err("érvénytelen kulcs".into());
    }
    Ok(base().join("store").join(format!("{key}.dat")))
}

#[tauri::command]
pub async fn p_store_get(key: String) -> Result<Option<String>, String> {
    match std::fs::read_to_string(store_path(&key)?) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
#[tauri::command]
pub async fn p_store_set(key: String, value: String) -> Result<(), String> {
    let p = store_path(&key)?;
    std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, value.as_bytes()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn p_store_del(key: String) -> Result<(), String> {
    match std::fs::remove_file(store_path(&key)?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[tauri::command]
pub fn p_info() -> serde_json::Value {
    let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    serde_json::json!({
        "hostname": if host.is_empty() { "Számítógép".to_string() } else { host },
        "dir": base().display().to_string(),
        "os": std::env::consts::OS,
    })
}

/// nyers bájtok írása: fejlécek x-path (relatív út), x-off (bájt eltolás; 0 = új fájl)
/// (aszinkron: a nagy hangfájlok írása ne a fő szálat fogja)
#[tauri::command]
pub async fn p_write(request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("nyers adat kell".into());
    };
    let h = request.headers();
    let path = rel(h.get("x-path").and_then(|v| v.to_str().ok()).ok_or("hiányzó útvonal")?)?;
    let off: u64 = h.get("x-off").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0);
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(off == 0).open(&path).map_err(|e| e.to_string())?;
    if off > 0 {
        f.seek(SeekFrom::Start(off)).map_err(|e| e.to_string())?;
    }
    f.write_all(data).map_err(|e| e.to_string())
}

/// fájl egy részének olvasása (megosztáskor küldjük darabokban)
#[tauri::command]
pub async fn p_read(path: String, off: u64, len: u64) -> Result<tauri::ipc::Response, String> {
    let mut f = std::fs::File::open(rel(&path)?).map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(off)).map_err(|e| e.to_string())?;
    let mut buf = Vec::with_capacity(len.min(16 << 20) as usize);
    f.take(len.min(16 << 20)).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(tauri::ipc::Response::new(buf))
}

#[tauri::command]
pub async fn p_list(path: String) -> Result<Vec<serde_json::Value>, String> {
    let d = rel(&path)?;
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(&d) else { return Ok(out) };
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        out.push(serde_json::json!({ "name": e.file_name().to_string_lossy(), "size": m.len(), "dir": m.is_dir() }));
    }
    Ok(out)
}

fn sha_file(p: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(p).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[tauri::command]
pub async fn p_sha(path: String) -> Result<String, String> {
    let p = rel(&path)?;
    tauri::async_runtime::spawn_blocking(move || sha_file(&p)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn p_delete(path: String) -> Result<(), String> {
    let p = rel(&path)?;
    let r = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
    match r {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[tauri::command]
pub async fn p_rename(from: String, to: String) -> Result<(), String> {
    let (a, b) = (rel(&from)?, rel(&to)?);
    std::fs::create_dir_all(b.parent().unwrap()).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&b);
    std::fs::rename(a, b).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn p_open(path: String) -> Result<(), String> {
    let p = if path.is_empty() { base() } else { rel(&path)? };
    let _ = std::fs::create_dir_all(if p.extension().is_some() { p.parent().unwrap().to_path_buf() } else { p.clone() });
    crate::hub::h_open_folder(p.display().to_string())
}

fn clean_name(s: &str) -> String {
    let n: String = s.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c }).collect();
    let n = n.trim().trim_matches('.').to_string();
    if n.is_empty() { "sav.wav".into() } else { n.chars().take(150).collect() }
}

/// egy fájl mentése a felhasználó által választott helyre; visszaadja a mentett útvonalat (vagy semmit, ha mégse)
#[tauri::command]
pub async fn p_export(app: tauri::AppHandle, path: String, name: String) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let src = rel(&path)?;
    let ext = src.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| "wav".into());
    let Some(dst) = app.dialog().file().set_file_name(clean_name(&name)).add_filter(ext.to_uppercase(), &[ext.as_str()]).blocking_save_file() else {
        return Ok(None);
    };
    let dst = dst.into_path().map_err(|e| e.to_string())?;
    let d2 = dst.clone();
    tauri::async_runtime::spawn_blocking(move || std::fs::copy(&src, &d2)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    Ok(Some(dst.display().to_string()))
}

/// több fájl mentése egy választott mappába: files = [[relatív út, fájlnév], ...]
#[tauri::command]
pub async fn p_export_all(app: tauri::AppHandle, files: Vec<(String, String)>, folder: String) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let mut list = vec![];
    for (p, n) in files {
        list.push((rel(&p)?, clean_name(&n)));
    }
    let Some(dir) = app.dialog().file().blocking_pick_folder() else {
        return Ok(None);
    };
    let dir = dir.into_path().map_err(|e| e.to_string())?.join(clean_name(&folder));
    let d2 = dir.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        std::fs::create_dir_all(&d2).map_err(|e| e.to_string())?;
        for (src, name) in list {
            std::fs::copy(&src, d2.join(name)).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;
    let _ = crate::hub::h_open_folder(dir.display().to_string());
    Ok(Some(dir.display().to_string()))
}

/* ---------- modellek ---------- */
fn model_path(name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.len() > 80 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("érvénytelen modellnév".into());
    }
    Ok(base().join("models").join(format!("{name}.onnx")))
}

/// a letöltött modellek: { név: méret }
#[tauri::command]
pub fn p_models() -> serde_json::Value {
    let mut m = serde_json::Map::new();
    if let Ok(rd) = std::fs::read_dir(base().join("models")) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if let Some(s) = n.strip_suffix(".onnx") {
                m.insert(s.to_string(), e.metadata().map(|x| x.len()).unwrap_or(0).into());
            }
        }
    }
    m.into()
}

/// modell letöltése a Hugging Face-ről (vagy a GlassHub splitter-models kiadásából) (folyamat: "p-dl" esemény), méret- és SHA-256 ellenőrzéssel
#[tauri::command]
pub async fn p_model_get(app: tauri::AppHandle, name: String, url: String, size: u64, sha: String) -> Result<(), String> {
    use futures_util::StreamExt;
    if !url.starts_with("https://huggingface.co/") && !url.starts_with("https://github.com/BSBlackone/GlassHub/releases/download/splitter-models/") {
        return Err("ismeretlen letöltési cím".into());
    }
    let dst = model_path(&name)?;
    if std::fs::metadata(&dst).map(|m| m.len() == size).unwrap_or(false) {
        return Ok(());
    }
    std::fs::create_dir_all(dst.parent().unwrap()).map_err(|e| e.to_string())?;
    let part = dst.with_extension("part");
    CANCEL_DL.store(false, Ordering::SeqCst);
    let client = reqwest::Client::builder().user_agent("GlassHub").build().map_err(|e| e.to_string())?;
    // megszakadt letöltés folytatása
    let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    let mut req = client.get(&url);
    if have > 0 && have < size {
        req = req.header("Range", format!("bytes={have}-"));
    }
    let resp = req.send().await.map_err(|e| format!("letöltési hiba: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("letöltési hiba: HTTP {}", resp.status().as_u16()));
    }
    let resume = resp.status().as_u16() == 206;
    let mut got = if resume { have } else { 0 };
    let mut f = std::fs::OpenOptions::new().create(true).write(true).append(resume).truncate(!resume).open(&part).map_err(|e| e.to_string())?;
    let mut stream = resp.bytes_stream();
    let mut last = std::time::Instant::now();
    while let Some(chunk) = stream.next().await {
        if CANCEL_DL.load(Ordering::SeqCst) {
            return Err("megszakítva".into());
        }
        let chunk = chunk.map_err(|e| format!("letöltési hiba: {e}"))?;
        f.write_all(&chunk).map_err(|e| e.to_string())?;
        got += chunk.len() as u64;
        if last.elapsed().as_millis() > 150 {
            last = std::time::Instant::now();
            let _ = app.emit("p-dl", serde_json::json!({ "name": name, "got": got, "total": size }));
        }
    }
    drop(f);
    let _ = app.emit("p-dl", serde_json::json!({ "name": name, "got": got, "total": size, "verify": true }));
    if got != size {
        let _ = std::fs::remove_file(&part);
        return Err(format!("hiányos letöltés ({got} / {size} bájt) – próbáld újra"));
    }
    let p2 = part.clone();
    let digest = tauri::async_runtime::spawn_blocking(move || sha_file(&p2)).await.map_err(|e| e.to_string())??;
    if !sha.is_empty() && digest != sha.to_lowercase() {
        let _ = std::fs::remove_file(&part);
        return Err("a letöltött modell sérült (ellenőrzőösszeg) – próbáld újra".into());
    }
    std::fs::rename(&part, &dst).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn p_model_cancel() {
    CANCEL_DL.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub async fn p_model_del(name: String) -> Result<(), String> {
    let p = model_path(&name)?;
    let _ = std::fs::remove_file(p.with_extension("part"));
    match std::fs::remove_file(p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/* ---------- "gsplit" protokoll: a splitter mappa fájljai a felületnek ---------- */
fn mime(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "ogg" => "audio/ogg",
        "m4a" | "aac" => "audio/mp4",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

pub fn protocol(req: &tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let resp = |code: u16, ct: &str, body: Vec<u8>| {
        tauri::http::Response::builder()
            .status(code)
            .header("Content-Type", ct)
            .header("Access-Control-Allow-Origin", "*")
            .header("Cache-Control", "no-store")
            .body(body)
            .unwrap()
    };
    if req.method() == tauri::http::Method::OPTIONS {
        return tauri::http::Response::builder()
            .status(204)
            .header("Access-Control-Allow-Origin", "*")
            .header("Access-Control-Allow-Headers", "*")
            .body(vec![])
            .unwrap();
    }
    let raw = req.uri().path().trim_start_matches('/');
    let path = percent_encoding::percent_decode_str(raw).decode_utf8_lossy().replace('\\', "/");
    let Ok(p) = rel(&path) else { return resp(400, "text/plain", b"bad path".to_vec()) };
    match std::fs::read(&p) {
        Ok(b) => resp(200, mime(&p), b),
        Err(_) => resp(404, "text/plain", b"not found".to_vec()),
    }
}
