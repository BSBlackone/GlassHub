// GlassCleaner: felesleges fájlok (ideiglenes fájlok, böngésző és program gyorsítótárak, shader cache,
// összeomlási jelentések, Lomtár, Windows Update maradékok) felmérése és törlése, valamint az
// automatikusan induló programok kezelése. Csak a felsorolt mappák TARTALMÁT törli, magukat a mappákat
// és a használatban lévő fájlokat nem; a rendszermappákhoz rendszergazdai (UAC) futtatás kell.
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Emitter;

#[derive(Clone)]
enum Spec {
    /// mappa tartalma; a megadott másodpercnél fiatalabb fájlok maradnak
    Dir(PathBuf, u64),
    /// egy mappa adott előtagú/kiterjesztésű fájljai (pl. thumbcache_*.db)
    Files(PathBuf, &'static str, &'static str),
    Recycle,
}
#[derive(Clone)]
struct Cat {
    id: &'static str,
    name: &'static str,
    desc: &'static str,
    group: &'static str,
    admin: bool,
    default: bool,
    specs: Vec<Spec>,
}

fn env(k: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(k).unwrap_or_default())
}
const DAY: u64 = 86_400;

/// Chromium alapú böngészők profiljainak gyorsítótárai
fn chromium(base: PathBuf) -> Vec<Spec> {
    let mut v = Vec::new();
    for sub in ["ShaderCache", "GrShaderCache", "GraphiteDawnCache"] {
        v.push(Spec::Dir(base.join(sub), 0));
    }
    if let Ok(rd) = std::fs::read_dir(&base) {
        for e in rd.flatten() {
            let p = e.path();
            if p.join("Preferences").exists() {
                for sub in [r"Cache", r"Code Cache", r"GPUCache", r"DawnGraphiteCache", r"DawnWebGPUCache", r"Service Worker\CacheStorage", r"Service Worker\ScriptCache"] {
                    v.push(Spec::Dir(p.join(sub), 0));
                }
            }
        }
    }
    v
}

#[cfg(windows)]
fn cats() -> Vec<Cat> {
    let la = env("LOCALAPPDATA");
    let ra = env("APPDATA");
    let win = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()));
    let pd = PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into()));
    let mut firefox = Vec::new();
    if let Ok(rd) = std::fs::read_dir(la.join(r"Mozilla\Firefox\Profiles")) {
        for e in rd.flatten() {
            firefox.push(Spec::Dir(e.path().join("cache2"), 0));
            firefox.push(Spec::Dir(e.path().join("startupCache"), 0));
        }
    }
    vec![
        Cat { id: "temp", name: "Ideiglenes fájlok", desc: "A programok által hátrahagyott ideiglenes fájlok (24 óránál régebbiek).", group: "system", admin: false, default: true, specs: vec![Spec::Dir(env("TEMP"), DAY)] },
        Cat { id: "recycle", name: "Lomtár", desc: "A Lomtárba helyezett fájlok végleges törlése.", group: "system", admin: false, default: false, specs: vec![Spec::Recycle] },
        Cat { id: "thumbs", name: "Bélyegkép gyorsítótár", desc: "Az Intéző képelőnézetei – szükség esetén újra elkészülnek.", group: "system", admin: false, default: false, specs: vec![Spec::Files(la.join(r"Microsoft\Windows\Explorer"), "thumbcache_", ".db"), Spec::Files(la.join(r"Microsoft\Windows\Explorer"), "iconcache_", ".db")] },
        Cat { id: "crash", name: "Összeomlási jelentések", desc: "Programok összeomlási memóriaképei és hibajelentései.", group: "system", admin: false, default: true, specs: vec![Spec::Dir(la.join("CrashDumps"), 0), Spec::Dir(la.join(r"Microsoft\Windows\WER\ReportArchive"), 0), Spec::Dir(la.join(r"Microsoft\Windows\WER\ReportQueue"), 0)] },
        Cat { id: "inet", name: "Internet gyorsítótár", desc: "A Windows és a régi Internet Explorer webes gyorsítótára.", group: "system", admin: false, default: true, specs: vec![Spec::Dir(la.join(r"Microsoft\Windows\INetCache"), 0)] },
        Cat { id: "shader", name: "DirectX és GPU shader cache", desc: "DirectX, NVIDIA, AMD és Intel shader gyorsítótár. A játékok újraépítik (az első indítás kicsit lassabb lehet).", group: "games", admin: false, default: false, specs: vec![Spec::Dir(la.join("D3DSCache"), 0), Spec::Dir(la.join(r"NVIDIA\DXCache"), 0), Spec::Dir(la.join(r"NVIDIA\GLCache"), 0), Spec::Dir(la.join(r"NVIDIA Corporation\NV_Cache"), 0), Spec::Dir(la.join(r"AMD\DxCache"), 0), Spec::Dir(la.join(r"AMD\DxcCache"), 0), Spec::Dir(la.join(r"AMD\GLCache"), 0), Spec::Dir(la.join(r"AMD\VkCache"), 0), Spec::Dir(env("USERPROFILE").join(r"AppData\LocalLow\Intel\ShaderCache"), 0)] },
        Cat { id: "steam", name: "Steam gyorsítótár", desc: "A Steam böngésző gyorsítótára, naplók és összeomlási fájlok.", group: "games", admin: false, default: true, specs: vec![Spec::Dir(la.join(r"Steam\htmlcache"), 0)].into_iter().chain(steam_specs()).collect() },
        Cat { id: "chrome", name: "Google Chrome", desc: "Gyorsítótár (a jelszavak, előzmények és sütik megmaradnak).", group: "browser", admin: false, default: true, specs: chromium(la.join(r"Google\Chrome\User Data")) },
        Cat { id: "edge", name: "Microsoft Edge", desc: "Gyorsítótár (a jelszavak, előzmények és sütik megmaradnak).", group: "browser", admin: false, default: true, specs: chromium(la.join(r"Microsoft\Edge\User Data")) },
        Cat { id: "brave", name: "Brave", desc: "Gyorsítótár (a jelszavak, előzmények és sütik megmaradnak).", group: "browser", admin: false, default: true, specs: chromium(la.join(r"BraveSoftware\Brave-Browser\User Data")) },
        Cat { id: "opera", name: "Opera / Opera GX", desc: "Gyorsítótár.", group: "browser", admin: false, default: true, specs: vec![Spec::Dir(la.join(r"Opera Software\Opera Stable\Cache"), 0), Spec::Dir(la.join(r"Opera Software\Opera GX Stable\Cache"), 0), Spec::Dir(ra.join(r"Opera Software\Opera Stable\Code Cache"), 0), Spec::Dir(ra.join(r"Opera Software\Opera GX Stable\Code Cache"), 0)] },
        Cat { id: "vivaldi", name: "Vivaldi", desc: "Gyorsítótár.", group: "browser", admin: false, default: true, specs: chromium(la.join(r"Vivaldi\User Data")) },
        Cat { id: "firefox", name: "Mozilla Firefox", desc: "Gyorsítótár.", group: "browser", admin: false, default: true, specs: firefox },
        Cat { id: "glassbrowser", name: "GlassBrowser", desc: "Gyorsítótár.", group: "browser", admin: false, default: true, specs: vec![Spec::Dir(ra.join(r"GlassBrowser\Cache"), 0), Spec::Dir(ra.join(r"GlassBrowser\Code Cache"), 0), Spec::Dir(ra.join(r"GlassBrowser\GPUCache"), 0)] },
        Cat { id: "discord", name: "Discord", desc: "Képek és videók gyorsítótára.", group: "apps", admin: false, default: true, specs: vec![Spec::Dir(ra.join(r"discord\Cache"), 0), Spec::Dir(ra.join(r"discord\Code Cache"), 0), Spec::Dir(ra.join(r"discord\GPUCache"), 0)] },
        Cat { id: "spotify", name: "Spotify", desc: "Offline nem mentett zenék gyorsítótára.", group: "apps", admin: false, default: false, specs: vec![Spec::Dir(la.join(r"Spotify\Data"), 0), Spec::Dir(la.join(r"Spotify\Browser\Cache"), 0)] },
        Cat { id: "teams", name: "Microsoft Teams", desc: "Gyorsítótár.", group: "apps", admin: false, default: true, specs: vec![Spec::Dir(la.join(r"Packages\MSTeams_8wekyb3d8bbwe\LocalCache\Microsoft\MSTeams\EBWebView\Default\Cache"), 0), Spec::Dir(ra.join(r"Microsoft\Teams\Cache"), 0)] },
        Cat { id: "wintemp", name: "Windows ideiglenes fájlok", desc: "A rendszer ideiglenes mappája (C:\\Windows\\Temp).", group: "admin", admin: true, default: false, specs: vec![Spec::Dir(win.join("Temp"), DAY)] },
        Cat { id: "wu", name: "Windows Update maradékok", desc: "Már telepített frissítések letöltött csomagjai.", group: "admin", admin: true, default: false, specs: vec![Spec::Dir(win.join(r"SoftwareDistribution\Download"), 3 * DAY)] },
        Cat { id: "do", name: "Kézbesítésoptimalizálás", desc: "A Windows frissítések megosztására tárolt fájlok.", group: "admin", admin: true, default: false, specs: vec![Spec::Dir(win.join(r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache"), 0)] },
        Cat { id: "wer", name: "Rendszer hibajelentések", desc: "A Windows hibajelentő és memóriaképek (Minidump).", group: "admin", admin: true, default: false, specs: vec![Spec::Dir(pd.join(r"Microsoft\Windows\WER\ReportArchive"), 0), Spec::Dir(pd.join(r"Microsoft\Windows\WER\ReportQueue"), 0), Spec::Dir(win.join("Minidump"), 0), Spec::Files(win.clone(), "MEMORY", ".DMP")] },
        Cat { id: "winlogs", name: "Windows naplófájlok", desc: "Telepítési és karbantartási naplók (CBS, DISM).", group: "admin", admin: true, default: false, specs: vec![Spec::Files(win.join(r"Logs\CBS"), "", ".log"), Spec::Files(win.join(r"Logs\DISM"), "", ".log"), Spec::Files(win.join(r"Logs\CBS"), "", ".cab")] },
    ]
}

#[cfg(windows)]
fn steam_specs() -> Vec<Spec> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let p: String = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam").and_then(|k| k.get_value("SteamPath")).unwrap_or_default();
    if p.is_empty() {
        return vec![];
    }
    let r = PathBuf::from(p.replace('/', "\\"));
    vec![Spec::Dir(r.join(r"appcache\httpcache"), 0), Spec::Dir(r.join("logs"), 0), Spec::Dir(r.join("dumps"), 0), Spec::Dir(r.join("depotcache"), 7 * DAY)]
}

#[cfg(not(windows))]
fn cats() -> Vec<Cat> {
    let h = env("HOME");
    vec![
        Cat { id: "caches", name: "Program gyorsítótárak", desc: "~/Library/Caches – a programok újra létrehozzák.", group: "system", admin: false, default: true, specs: vec![Spec::Dir(h.join("Library/Caches"), DAY)] },
        Cat { id: "logs", name: "Naplófájlok", desc: "~/Library/Logs", group: "system", admin: false, default: true, specs: vec![Spec::Dir(h.join("Library/Logs"), DAY)] },
        Cat { id: "trash", name: "Kuka", desc: "A Kukába helyezett fájlok végleges törlése.", group: "system", admin: false, default: false, specs: vec![Spec::Dir(h.join(".Trash"), 0)] },
        Cat { id: "xcode", name: "Xcode DerivedData", desc: "Fejlesztői build maradékok.", group: "apps", admin: false, default: false, specs: vec![Spec::Dir(h.join("Library/Developer/Xcode/DerivedData"), 0)] },
        Cat { id: "chrome", name: "Google Chrome", desc: "Gyorsítótár.", group: "browser", admin: false, default: true, specs: chromium(h.join("Library/Application Support/Google/Chrome")) },
        Cat { id: "brave", name: "Brave", desc: "Gyorsítótár.", group: "browser", admin: false, default: true, specs: chromium(h.join("Library/Application Support/BraveSoftware/Brave-Browser")) },
        Cat { id: "discord", name: "Discord", desc: "Gyorsítótár.", group: "apps", admin: false, default: true, specs: vec![Spec::Dir(h.join("Library/Application Support/discord/Cache"), 0), Spec::Dir(h.join("Library/Application Support/discord/Code Cache"), 0)] },
    ]
}

/* ---------- Lomtár ---------- */
#[cfg(windows)]
fn recycle_size() -> (u64, u64) {
    use windows_sys::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    unsafe {
        let mut i: SHQUERYRBINFO = std::mem::zeroed();
        i.cbSize = std::mem::size_of::<SHQUERYRBINFO>() as u32;
        if SHQueryRecycleBinW(std::ptr::null(), &mut i) == 0 {
            return (i.i64Size as u64, i.i64NumItems as u64);
        }
    }
    (0, 0)
}
#[cfg(windows)]
fn recycle_empty() -> bool {
    use windows_sys::Win32::UI::Shell::{SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND};
    unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) == 0 }
}
#[cfg(not(windows))]
fn recycle_size() -> (u64, u64) {
    (0, 0)
}
#[cfg(not(windows))]
fn recycle_empty() -> bool {
    false
}

fn spec_size(s: &Spec) -> (u64, u64) {
    match s {
        Spec::Dir(p, _) if !p.is_absolute() => (0, 0),
        Spec::Dir(p, age) => crate::winutil::dir_size(p, *age),
        Spec::Files(d, pre, suf) => {
            let mut r = (0, 0);
            if let Ok(rd) = std::fs::read_dir(d) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().to_lowercase();
                    if n.starts_with(&pre.to_lowercase()) && n.ends_with(&suf.to_lowercase()) {
                        if let Ok(m) = e.metadata() {
                            if m.is_file() {
                                r.0 += m.len();
                                r.1 += 1;
                            }
                        }
                    }
                }
            }
            r
        }
        Spec::Recycle => recycle_size(),
    }
}

/// a mappa tartalmának törlése; (felszabadított bájt, törölt fájl, sikertelen)
fn clean_dir(root: &Path, min_age: u64) -> (u64, u64, u64) {
    let (mut freed, mut n, mut fail) = (0u64, 0u64, 0u64);
    // biztonság: csak abszolút, nem gyökér mappa (ha egy környezeti változó üres, a relatív út a
    // program mappájára mutatna)
    if !root.is_absolute() || !root.is_dir() || root.parent().is_none() || root.components().count() < 3 {
        return (0, 0, 0);
    }
    let now = std::time::SystemTime::now();
    fn walk(d: &Path, min_age: u64, now: std::time::SystemTime, acc: &mut (u64, u64, u64)) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let p = e.path();
            if ft.is_symlink() {
                // a link maga törölhető, a célja nem
                if min_age == 0 && (std::fs::remove_dir(&p).is_ok() || std::fs::remove_file(&p).is_ok()) {
                    acc.1 += 1;
                }
                continue;
            }
            if ft.is_dir() {
                walk(&p, min_age, now, acc);
                // csak ha üres lett – és korhatárnál (pl. Temp) csak a régi mappát: egy éppen futó program
                // frissen létrehozott (még üres) munkamappáját nem vesszük ki alóla
                let old_enough = min_age == 0 || e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| now.duration_since(t).ok()).map(|d| d.as_secs() >= min_age).unwrap_or(false);
                if old_enough {
                    let _ = std::fs::remove_dir(&p);
                }
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            if min_age > 0 {
                let age = m.modified().ok().and_then(|t| now.duration_since(t).ok()).map(|d| d.as_secs()).unwrap_or(u64::MAX);
                if age < min_age {
                    continue;
                }
            }
            let len = m.len();
            let mut r = std::fs::remove_file(&p);
            if r.is_err() && m.permissions().readonly() {
                let mut perm = m.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perm.set_readonly(false);
                let _ = std::fs::set_permissions(&p, perm);
                r = std::fs::remove_file(&p);
            }
            match r {
                Ok(_) => {
                    acc.0 += len;
                    acc.1 += 1;
                }
                Err(_) => acc.2 += 1,
            }
        }
    }
    let mut acc = (0, 0, 0);
    walk(root, min_age, now, &mut acc);
    freed += acc.0;
    n += acc.1;
    fail += acc.2;
    (freed, n, fail)
}

fn clean_spec(s: &Spec) -> (u64, u64, u64) {
    match s {
        Spec::Dir(p, age) => clean_dir(p, *age),
        Spec::Files(d, pre, suf) => {
            let mut r = (0, 0, 0);
            if !d.is_absolute() {
                return r;
            }
            if let Ok(rd) = std::fs::read_dir(d) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().to_lowercase();
                    if n.starts_with(&pre.to_lowercase()) && n.ends_with(&suf.to_lowercase()) {
                        let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                        if std::fs::remove_file(e.path()).is_ok() {
                            r.0 += len;
                            r.1 += 1;
                        } else {
                            r.2 += 1;
                        }
                    }
                }
            }
            r
        }
        Spec::Recycle => {
            let (sz, cnt) = recycle_size();
            if recycle_empty() {
                (sz, cnt, 0)
            } else {
                (0, 0, if cnt > 0 { 1 } else { 0 })
            }
        }
    }
}

fn clean_ids(ids: &[String], app: Option<&tauri::AppHandle>) -> Value {
    let (mut freed, mut files, mut fail) = (0u64, 0u64, 0u64);
    let mut per = serde_json::Map::new();
    for c in cats().into_iter().filter(|c| ids.iter().any(|i| i == c.id)) {
        if let Some(a) = app {
            let _ = a.emit("cl-progress", json!({ "id": c.id, "name": c.name }));
        }
        let mut cf = 0u64;
        for s in &c.specs {
            let r = clean_spec(s);
            cf += r.0;
            freed += r.0;
            files += r.1;
            fail += r.2;
        }
        per.insert(c.id.to_string(), json!(cf));
    }
    json!({ "freed": freed, "files": files, "failed": fail, "per": per })
}

/* ---------- rendszergazdai belső feladatok (GlassHub.exe --gh-elevated ...) ---------- */
pub fn elevated_clean(data: &Value) -> Value {
    let ids: Vec<String> = data["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    clean_ids(&ids, None)
}
pub fn elevated_startup(data: &Value) -> Value {
    match set_startup(data["src"].as_str().unwrap_or(""), data["name"].as_str().unwrap_or(""), data["on"].as_bool().unwrap_or(true)) {
        Ok(_) => json!({ "ok": true }),
        Err(e) => json!({ "error": e }),
    }
}

/* ---------- automatikusan induló programok (Windows) ---------- */
#[cfg(windows)]
mod startup {
    use super::*;
    use winreg::{enums::*, RegKey, RegValue};
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
    pub struct Src {
        pub id: &'static str,
        pub hive: winreg::HKEY,
        pub run: &'static str,
        pub approved: &'static str,
        pub folder: bool,
        pub admin: bool,
    }
    pub fn sources() -> Vec<Src> {
        vec![
            Src { id: "hkcu", hive: HKEY_CURRENT_USER, run: r"Software\Microsoft\Windows\CurrentVersion\Run", approved: "Run", folder: false, admin: false },
            Src { id: "hklm", hive: HKEY_LOCAL_MACHINE, run: r"Software\Microsoft\Windows\CurrentVersion\Run", approved: "Run", folder: false, admin: true },
            Src { id: "hklm32", hive: HKEY_LOCAL_MACHINE, run: r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run", approved: "Run32", folder: false, admin: true },
            Src { id: "folder", hive: HKEY_CURRENT_USER, run: "", approved: "StartupFolder", folder: true, admin: false },
            Src { id: "folder_all", hive: HKEY_LOCAL_MACHINE, run: "", approved: "StartupFolder", folder: true, admin: true },
        ]
    }
    pub fn folder_path(s: &Src) -> PathBuf {
        if s.hive == HKEY_CURRENT_USER {
            env("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs\Startup")
        } else {
            PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into())).join(r"Microsoft\Windows\Start Menu\Programs\StartUp")
        }
    }
    fn enabled(s: &Src, name: &str) -> bool {
        RegKey::predef(s.hive).open_subkey(format!(r"{APPROVED}\{}", s.approved)).and_then(|k| k.get_raw_value(name)).map(|v| v.bytes.first().map(|b| b % 2 == 0).unwrap_or(true)).unwrap_or(true)
    }
    pub fn list() -> Vec<Value> {
        let mut out = Vec::new();
        for s in sources() {
            if s.folder {
                let Ok(rd) = std::fs::read_dir(folder_path(&s)) else { continue };
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().to_string();
                    if n.eq_ignore_ascii_case("desktop.ini") {
                        continue;
                    }
                    out.push(json!({ "src": s.id, "name": n, "cmd": e.path().display().to_string(), "on": enabled(&s, &n), "admin": s.admin }));
                }
            } else if let Ok(k) = RegKey::predef(s.hive).open_subkey(s.run) {
                for (n, v) in k.enum_values().flatten() {
                    out.push(json!({ "src": s.id, "name": n, "cmd": v.to_string(), "on": enabled(&s, &n), "admin": s.admin }));
                }
            }
        }
        out
    }
    pub fn set(src: &str, name: &str, on: bool) -> Result<(), String> {
        let s = sources().into_iter().find(|s| s.id == src).ok_or("ismeretlen forrás")?;
        let (k, _) = RegKey::predef(s.hive).create_subkey(format!(r"{APPROVED}\{}", s.approved)).map_err(|e| e.to_string())?;
        let mut bytes = vec![if on { 2u8 } else { 3u8 }, 0, 0, 0];
        let ft: u64 = if on { 0 } else { (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) + 11_644_473_600) * 10_000_000 };
        bytes.extend_from_slice(&ft.to_le_bytes());
        k.set_raw_value(name, &RegValue { bytes: bytes.into(), vtype: REG_BINARY }).map_err(|e| e.to_string())
    }
    pub fn needs_admin(src: &str) -> bool {
        sources().iter().any(|s| s.id == src && s.admin)
    }
}

fn set_startup(src: &str, name: &str, on: bool) -> Result<(), String> {
    #[cfg(windows)]
    return startup::set(src, name, on);
    #[cfg(not(windows))]
    {
        let _ = (src, name, on);
        Err("csak Windowson".into())
    }
}

/* ---------- parancsok ---------- */
static BUSY: AtomicBool = AtomicBool::new(false);

#[tauri::command]
pub async fn cl_scan() -> Vec<Value> {
    tauri::async_runtime::spawn_blocking(|| {
        cats()
            .into_iter()
            .map(|c| {
                let (mut size, mut count) = (0u64, 0u64);
                let mut exists = false;
                for s in &c.specs {
                    match s {
                        Spec::Dir(p, _) | Spec::Files(p, _, _) => exists |= p.is_absolute() && p.exists(),
                        Spec::Recycle => exists = true,
                    }
                    let r = spec_size(s);
                    size += r.0;
                    count += r.1;
                }
                json!({ "id": c.id, "name": c.name, "desc": c.desc, "group": c.group, "admin": c.admin, "default": c.default, "size": size, "count": count, "exists": exists })
            })
            .filter(|v| v["exists"].as_bool().unwrap_or(false))
            .collect()
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn cl_clean(app: tauri::AppHandle, ids: Vec<String>) -> Result<Value, String> {
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("a takarítás már folyamatban van".into());
    }
    let r = tauri::async_runtime::spawn_blocking(move || {
        let all = cats();
        let is_admin = |id: &String| all.iter().any(|c| c.id == id && c.admin);
        let (adm, usr): (Vec<String>, Vec<String>) = ids.into_iter().partition(|i| is_admin(i));
        let mut res = clean_ids(&usr, Some(&app));
        if !adm.is_empty() {
            let _ = app.emit("cl-progress", json!({ "id": "admin", "name": "Rendszerfájlok (rendszergazdaként)" }));
            let r2 = if crate::winutil::is_elevated() { Ok(clean_ids(&adm, None)) } else { crate::winutil::self_elevated("clean", &json!({ "ids": adm })) };
            match r2 {
                Ok(v) => {
                    for k in ["freed", "files", "failed"] {
                        res[k] = json!(res[k].as_u64().unwrap_or(0) + v[k].as_u64().unwrap_or(0));
                    }
                    if let (Some(a), Some(b)) = (res["per"].as_object_mut(), v["per"].as_object()) {
                        for (k, x) in b {
                            a.insert(k.clone(), x.clone());
                        }
                    }
                }
                Err(e) => res["admin_error"] = json!(e),
            }
        }
        // összesítés a statisztikához
        let p = crate::winutil::glass_dir("cleaner.json");
        let mut st: Value = crate::winutil::load_json(&p);
        if !st.is_object() {
            st = json!({});
        }
        st["total"] = json!(st["total"].as_u64().unwrap_or(0) + res["freed"].as_u64().unwrap_or(0));
        st["runs"] = json!(st["runs"].as_u64().unwrap_or(0) + 1);
        st["last"] = json!(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
        let _ = crate::winutil::save_json(&p, &st);
        res["stats"] = st;
        res
    })
    .await
    .map_err(|e| e.to_string());
    BUSY.store(false, Ordering::SeqCst);
    r
}

#[tauri::command]
pub fn cl_stats() -> Value {
    crate::winutil::load_json(&crate::winutil::glass_dir("cleaner.json"))
}

#[tauri::command]
pub fn cl_startup_list() -> Vec<Value> {
    #[cfg(windows)]
    return startup::list();
    #[cfg(not(windows))]
    Vec::new()
}

#[tauri::command]
pub async fn cl_startup_set(src: String, name: String, on: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        if startup::needs_admin(&src) && !crate::winutil::is_elevated() {
            let v = tauri::async_runtime::spawn_blocking(move || crate::winutil::self_elevated("startup", &json!({ "src": src, "name": name, "on": on }))).await.map_err(|e| e.to_string())??;
            return match v["error"].as_str() {
                Some(e) => Err(e.to_string()),
                None => Ok(()),
            };
        }
    }
    set_startup(&src, &name, on)
}

/// a legnagyobb fájlok a felhasználói mappában (Letöltések, Dokumentumok, Asztal, Videók)
#[tauri::command]
pub async fn cl_big_files() -> Vec<Value> {
    tauri::async_runtime::spawn_blocking(|| {
        let home = env(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        let mut found: Vec<(u64, PathBuf)> = Vec::new();
        for sub in ["Downloads", "Documents", "Desktop", "Videos", "Movies", "Music", "Pictures"] {
            let mut stack = vec![(home.join(sub), 0)];
            while let Some((d, depth)) = stack.pop() {
                let Ok(rd) = std::fs::read_dir(&d) else { continue };
                for e in rd.flatten() {
                    let Ok(ft) = e.file_type() else { continue };
                    if ft.is_symlink() {
                        continue;
                    }
                    if ft.is_dir() && depth < 8 {
                        stack.push((e.path(), depth + 1));
                    } else if let Ok(m) = e.metadata() {
                        if m.len() > 200 * 1024 * 1024 {
                            found.push((m.len(), e.path()));
                        }
                    }
                }
            }
        }
        found.sort_by(|a, b| b.0.cmp(&a.0));
        found.into_iter().take(40).map(|(s, p)| json!({ "size": s, "path": p.display().to_string(), "name": p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default() })).collect()
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub fn cl_reveal(path: String) -> Result<(), String> {
    crate::hub::h_open_folder(path)
}
/// fájl a Lomtárba (nem végleges törlés)
#[tauri::command]
pub async fn cl_trash(path: String) -> Result<(), String> {
    // a PowerShell indítása ~0,5–1 mp: háttérszálon, hogy a felület ne akadjon meg
    tauri::async_runtime::spawn_blocking(move || trash(path)).await.map_err(|e| e.to_string())?
}
fn trash(path: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        let script = format!("Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile({}, 'OnlyErrorDialogs', 'SendToRecycleBin')", crate::winutil::ps_quote(&path));
        crate::winutil::powershell(&script).map(|_| ())
    }
    #[cfg(target_os = "macos")]
    {
        let p = path.replace('"', "\\\"");
        std::process::Command::new("osascript").args(["-e", &format!("tell application \"Finder\" to delete POSIX file \"{p}\"")]).output().map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    std::fs::remove_file(path).map_err(|e| e.to_string())
}
