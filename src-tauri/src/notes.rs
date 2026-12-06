// GlassHub Notes: a jegyzetek helyi tárolása (%LOCALAPPDATA%\Glass\notes, macOS: ~/Library/Application Support/Glass/notes)
// A felület kulcs–érték párokat ment: "me", "index", "doc_<jegyzet azonosító>".
use std::path::PathBuf;

fn dir() -> PathBuf {
    crate::hub::local_dir("Glass").join("notes")
}
fn path(key: &str) -> Result<PathBuf, String> {
    if key.is_empty() || key.len() > 160 || !key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) || key.starts_with('.') {
        return Err("érvénytelen kulcs".into());
    }
    Ok(dir().join(format!("{key}.dat")))
}

#[tauri::command]
pub async fn n_store_get(key: String) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path(&key)?) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
#[tauri::command]
pub async fn n_store_set(key: String, value: String) -> Result<(), String> {
    let p = path(&key)?;
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, value.as_bytes()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn n_store_del(key: String) -> Result<(), String> {
    match std::fs::remove_file(path(&key)?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}
#[tauri::command]
pub fn n_info() -> serde_json::Value {
    let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    // a gépnév szebb formában (DESKTOP-QUKSCA8 → marad; üres → "Számítógép")
    serde_json::json!({ "hostname": if host.is_empty() { "Számítógép".to_string() } else { host }, "dir": dir().display().to_string() })
}
#[tauri::command]
pub fn n_open_dir() -> Result<(), String> {
    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    crate::hub::h_open_folder(d.display().to_string())
}
