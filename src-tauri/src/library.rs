// GlassLibrary: az összes telepített játék egy helyen – Steam, Epic, GOG, Ubisoft Connect, EA, Battle.net,
// Riot, Xbox (PC Game Pass) és saját hozzáadott programok. Indítás, játékidő mérés, kedvencek, borítóképek.
// Saját adatok: %LOCALAPPDATA%\Glass\library.json
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub dir: String,
    pub exe: String,
    pub launch: String,
    pub cover: String,
    pub cover_local: String,
    pub size: u64,
    pub steam_playtime: u64,
    pub steam_last: u64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Meta {
    pub fav: bool,
    pub hidden: bool,
    pub playtime: u64, // másodperc (saját mérés)
    pub last: u64,
    pub cover: String,
    pub name: String,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Store {
    meta: HashMap<String, Meta>,
    custom: Vec<Game>,
}

static GAMES: Mutex<Vec<Game>> = Mutex::new(Vec::new());
static RUNNING: Mutex<Vec<String>> = Mutex::new(Vec::new());
fn store() -> &'static Mutex<Store> {
    static S: OnceLock<Mutex<Store>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(crate::winutil::load_json(&store_path())))
}
fn store_path() -> PathBuf {
    crate::winutil::glass_dir("library.json")
}
fn save() {
    let s = store().lock().unwrap();
    let _ = crate::winutil::save_json(&store_path(), &*s);
}
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/* ---------- Valve KeyValues (VDF/ACF) ---------- */
#[derive(Debug, Clone)]
pub enum Kv {
    S(String),
    O(Vec<(String, Kv)>),
}
impl Kv {
    pub fn get(&self, k: &str) -> Option<&Kv> {
        match self {
            Kv::O(v) => v.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn s(&self, k: &str) -> String {
        match self.get(k) {
            Some(Kv::S(s)) => s.clone(),
            _ => String::new(),
        }
    }
    pub fn path(&self, p: &[&str]) -> Option<&Kv> {
        let mut c = self;
        for k in p {
            c = c.get(k)?;
        }
        Some(c)
    }
    pub fn items(&self) -> &[(String, Kv)] {
        match self {
            Kv::O(v) => v,
            _ => &[],
        }
    }
}
pub fn vdf(src: &str) -> Kv {
    let mut toks: Vec<(bool, String)> = Vec::new(); // (idézett szöveg?, érték)
    let mut it = src.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                let mut s = String::new();
                while let Some(c) = it.next() {
                    match c {
                        '\\' => match it.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(o) => s.push(o),
                            None => {}
                        },
                        '"' => break,
                        o => s.push(o),
                    }
                }
                toks.push((true, s));
            }
            '{' | '}' => toks.push((false, c.to_string())),
            '/' if it.peek() == Some(&'/') => {
                for c in it.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            c if c.is_whitespace() => {}
            c => {
                let mut s = c.to_string();
                while let Some(&n) = it.peek() {
                    if n.is_whitespace() || n == '{' || n == '}' || n == '"' {
                        break;
                    }
                    s.push(n);
                    it.next();
                }
                toks.push((true, s));
            }
        }
    }
    fn obj(t: &[(bool, String)], i: &mut usize) -> Vec<(String, Kv)> {
        let mut out = Vec::new();
        while *i < t.len() {
            let (q, k) = &t[*i];
            if !q && k == "}" {
                *i += 1;
                break;
            }
            *i += 1;
            if *i >= t.len() {
                break;
            }
            let (q2, v) = &t[*i];
            if !q2 && v == "{" {
                *i += 1;
                out.push((k.clone(), Kv::O(obj(t, i))));
            } else {
                *i += 1;
                out.push((k.clone(), Kv::S(v.clone())));
            }
        }
        out
    }
    let mut i = 0;
    Kv::O(obj(&toks, &mut i))
}

/* ---------- Steam ---------- */
fn steam_root() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use winreg::{enums::*, RegKey};
        if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam") {
            if let Ok(p) = k.get_value::<String, _>("SteamPath") {
                let p = PathBuf::from(p.replace('/', "\\"));
                if p.exists() {
                    return Some(p);
                }
            }
        }
        for p in [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"] {
            if Path::new(p).exists() {
                return Some(p.into());
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        let h = PathBuf::from(std::env::var_os("HOME")?);
        [h.join("Library/Application Support/Steam"), h.join(".steam/steam"), h.join(".local/share/Steam")].into_iter().find(|p| p.exists())
    }
}

fn steam_cover(root: &Path, appid: &str) -> String {
    let lc = root.join("appcache").join("librarycache");
    let flat = lc.join(format!("{appid}_library_600x900.jpg"));
    if flat.exists() {
        return flat.display().to_string();
    }
    // újabb Steam: librarycache/<appid>/.../library_600x900.jpg
    let d = lc.join(appid);
    let mut stack = vec![(d, 0)];
    while let Some((p, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&p) else { continue };
        for e in rd.flatten() {
            let ep = e.path();
            if ep.is_dir() && depth < 2 {
                stack.push((ep, depth + 1));
            } else if ep.file_name().and_then(|n| n.to_str()).map(|n| n.starts_with("library_600x900")).unwrap_or(false) {
                return ep.display().to_string();
            }
        }
    }
    String::new()
}

fn scan_steam(out: &mut Vec<Game>) {
    let Some(root) = steam_root() else { return };
    let mut libs = vec![root.clone()];
    if let Ok(t) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
        let kv = vdf(&t);
        if let Some(lf) = kv.get("libraryfolders") {
            for (_, v) in lf.items() {
                let p = match v {
                    Kv::O(_) => v.s("path"),
                    Kv::S(s) => s.clone(),
                };
                if !p.is_empty() {
                    let pb = PathBuf::from(p.replace("\\\\", "\\"));
                    if !libs.iter().any(|l| l.to_string_lossy().eq_ignore_ascii_case(&pb.to_string_lossy())) {
                        libs.push(pb);
                    }
                }
            }
        }
    }
    // Steam játékidő: userdata/<id>/config/localconfig.vdf
    let mut play: HashMap<String, (u64, u64)> = HashMap::new();
    if let Ok(rd) = std::fs::read_dir(root.join("userdata")) {
        for u in rd.flatten() {
            let Ok(t) = std::fs::read_to_string(u.path().join("config").join("localconfig.vdf")) else { continue };
            let kv = vdf(&t);
            if let Some(apps) = kv.path(&["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"]) {
                for (id, a) in apps.items() {
                    let pt = a.s("Playtime").parse::<u64>().unwrap_or(0);
                    let lp = a.s("LastPlayed").parse::<u64>().unwrap_or(0);
                    let e = play.entry(id.clone()).or_default();
                    e.0 = e.0.max(pt);
                    e.1 = e.1.max(lp);
                }
            }
        }
    }
    const SKIP: &[&str] = &["228980", "1070560", "1391110", "1628350", "1493710", "2180100", "250820", "1826330"];
    for lib in libs {
        let sa = lib.join("steamapps");
        let Ok(rd) = std::fs::read_dir(&sa) else { continue };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if !n.starts_with("appmanifest_") || !n.ends_with(".acf") {
                continue;
            }
            let Ok(t) = std::fs::read_to_string(e.path()) else { continue };
            let kv = vdf(&t);
            let Some(a) = kv.get("AppState") else { continue };
            let appid = a.s("appid");
            let name = a.s("name");
            let low = name.to_lowercase();
            if appid.is_empty() || SKIP.contains(&appid.as_str()) || low.contains("redistributable") || low.starts_with("proton") || low.contains("steam linux runtime") || low.contains("steamvr") && low.contains("tool") {
                continue;
            }
            let dir = sa.join("common").join(a.s("installdir"));
            let (pt, lp) = play.get(&appid).cloned().unwrap_or((0, 0));
            out.push(Game {
                id: format!("steam:{appid}"),
                name,
                platform: "steam".into(),
                dir: dir.display().to_string(),
                launch: format!("steam://rungameid/{appid}"),
                cover: format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{appid}/library_600x900.jpg"),
                cover_local: steam_cover(&root, &appid),
                size: a.s("SizeOnDisk").parse().unwrap_or(0),
                steam_playtime: pt * 60,
                steam_last: lp,
                ..Default::default()
            });
        }
    }
}

/* ---------- Epic Games ---------- */
fn scan_epic(out: &mut Vec<Game>) {
    #[cfg(windows)]
    let dir = PathBuf::from(std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into())).join(r"Epic\EpicGamesLauncher\Data\Manifests");
    #[cfg(not(windows))]
    let dir = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support/Epic/EpicGamesLauncher/Data/Manifests");
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if e.path().extension().and_then(|x| x.to_str()) != Some("item") {
            continue;
        }
        let Ok(b) = std::fs::read(e.path()) else { continue };
        let Ok(v) = serde_json::from_slice::<Value>(&b) else { continue };
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        if v["bIsIncompleteInstall"].as_bool().unwrap_or(false) || (!s("MainGameAppName").is_empty() && s("MainGameAppName") != s("AppName")) {
            continue;
        }
        let cats = v["AppCategories"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(",")).unwrap_or_default();
        if !cats.is_empty() && !cats.contains("games") {
            continue;
        }
        let dir = s("InstallLocation");
        out.push(Game {
            id: format!("epic:{}", s("AppName")),
            name: s("DisplayName"),
            platform: "epic".into(),
            exe: if dir.is_empty() { String::new() } else { Path::new(&dir).join(s("LaunchExecutable")).display().to_string() },
            dir,
            launch: format!("com.epicgames.launcher://apps/{}%3A{}%3A{}?action=launch&silent=true", s("CatalogNamespace"), s("CatalogItemId"), s("AppName")),
            size: v["InstallSize"].as_u64().unwrap_or(0),
            ..Default::default()
        });
    }
}

/* ---------- Windows: GOG, Ubisoft, Xbox, telepített programok (EA, Battle.net, Riot, Rockstar…) ---------- */
#[cfg(windows)]
fn scan_windows(out: &mut Vec<Game>) {
    use winreg::{enums::*, RegKey};
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    // GOG
    for base in [r"SOFTWARE\WOW6432Node\GOG.com\Games", r"SOFTWARE\GOG.com\Games"] {
        let Ok(k) = hklm.open_subkey(base) else { continue };
        for id in k.enum_keys().flatten() {
            let Ok(g) = k.open_subkey(&id) else { continue };
            let v = |n: &str| g.get_value::<String, _>(n).unwrap_or_default();
            let gid = { let x = v("gameID"); if x.is_empty() { id.clone() } else { x } };
            if out.iter().any(|x| x.id == format!("gog:{gid}")) || v("dependsOn").len() > 0 {
                continue;
            }
            let exe = v("exe");
            out.push(Game { id: format!("gog:{gid}"), name: v("gameName"), platform: "gog".into(), dir: v("path"), launch: if exe.is_empty() { format!("goggalaxy://openGameView/{gid}") } else { String::new() }, exe, ..Default::default() });
        }
    }
    // Ubisoft Connect
    if let Ok(k) = hklm.open_subkey(r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs") {
        for id in k.enum_keys().flatten() {
            let Ok(g) = k.open_subkey(&id) else { continue };
            let dir: String = g.get_value("InstallDir").unwrap_or_default();
            if dir.is_empty() {
                continue;
            }
            let name = Path::new(dir.trim_end_matches(['/', '\\'])).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(id.clone());
            out.push(Game { id: format!("ubi:{id}"), name, platform: "ubisoft".into(), dir: dir.replace('/', "\\"), launch: format!("uplay://launch/{id}/0"), ..Default::default() });
        }
    }
    // telepített programok ismert kiadóktól
    let publishers = [("electronic arts", "ea"), ("blizzard", "battlenet"), ("riot games", "riot"), ("rockstar games", "rockstar"), ("activision", "battlenet"), ("bethesda", "other"), ("mojang", "other"), ("cd projekt", "other"), ("square enix", "other")];
    let launchers = ["ea app", "origin", "battle.net", "riot client", "rockstar games launcher", "rockstar games social club", "minecraft launcher"];
    for (hive, path) in [(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"), (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"), (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall")] {
        let Ok(k) = RegKey::predef(hive).open_subkey(path) else { continue };
        for sub in k.enum_keys().flatten() {
            let Ok(g) = k.open_subkey(&sub) else { continue };
            let v = |n: &str| g.get_value::<String, _>(n).unwrap_or_default();
            let (name, publ) = (v("DisplayName"), v("Publisher").to_lowercase());
            if name.is_empty() || launchers.iter().any(|l| name.to_lowercase() == *l) || v("SystemComponent") == "1" {
                continue;
            }
            let Some((_, plat)) = publishers.iter().find(|(p, _)| publ.contains(p)) else { continue };
            let un = v("UninstallString");
            let mut launch = String::new();
            let mut exe = v("DisplayIcon").split(',').next().unwrap_or("").trim_matches('"').to_string();
            // Riot: RiotClientServices.exe --uninstall-product=valorant → --launch-product=valorant
            if *plat == "riot" && un.contains("--uninstall-product=") {
                let rcs = un.split('"').nth(1).unwrap_or("").to_string();
                let prod = un.split("--uninstall-product=").nth(1).unwrap_or("").split_whitespace().next().unwrap_or("");
                let patch = un.split("--uninstall-patchline=").nth(1).unwrap_or("live").split_whitespace().next().unwrap_or("live");
                launch = format!("exe:{rcs}|--launch-product={prod} --launch-patchline={patch}");
                exe = String::new();
            }
            if launch.is_empty() && !exe.to_lowercase().ends_with(".exe") {
                continue;
            }
            if exe.to_lowercase().contains("unins") || exe.to_lowercase().contains("uninstall") {
                continue;
            }
            let dir = { let d = v("InstallLocation"); if d.is_empty() { Path::new(&exe).parent().map(|p| p.display().to_string()).unwrap_or_default() } else { d } };
            let id = format!("{plat}:{}", sub.to_lowercase());
            if out.iter().any(|x| x.id == id || (!x.dir.is_empty() && x.dir.eq_ignore_ascii_case(&dir))) {
                continue;
            }
            out.push(Game { id, name, platform: plat.to_string(), dir, exe, launch, size: g.get_value::<u32, _>("EstimatedSize").map(|k| k as u64 * 1024).unwrap_or(0), ..Default::default() });
        }
    }
    // Xbox / PC Game Pass: <meghajtó>:\XboxGames\<játék>\Content\MicrosoftGame.config
    for d in b'C'..=b'Z' {
        let root = PathBuf::from(format!("{}:\\XboxGames", d as char));
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        for e in rd.flatten() {
            let cfg = e.path().join("Content").join("MicrosoftGame.config");
            let Ok(x) = std::fs::read_to_string(&cfg) else { continue };
            let attr = |tag: &str, a: &str| -> String {
                x.find(&format!("<{tag}")).and_then(|i| { let rest = &x[i..]; let end = rest.find('>')?; let t = &rest[..end]; let j = t.find(&format!("{a}=\""))?; Some(t[j + a.len() + 2..].split('"').next()?.to_string()) }).unwrap_or_default()
            };
            let ident = attr("Identity", "Name");
            let mut name = attr("ShellVisuals", "DefaultDisplayName");
            if name.is_empty() || name.starts_with("ms-resource") {
                name = e.file_name().to_string_lossy().to_string();
            }
            let appid = { let a = attr("Executable", "Id"); if a.is_empty() { "Game".to_string() } else { a } };
            let logo = attr("ShellVisuals", "Square150x150Logo");
            out.push(Game {
                id: format!("xbox:{ident}"),
                name,
                platform: "xbox".into(),
                dir: e.path().join("Content").display().to_string(),
                launch: format!("xbox:{ident}|{appid}"),
                cover_local: if logo.is_empty() { String::new() } else { e.path().join("Content").join(logo).display().to_string() },
                ..Default::default()
            });
        }
    }
}
#[cfg(not(windows))]
fn scan_windows(_: &mut Vec<Game>) {}

fn scan_all() -> Vec<Game> {
    let mut v = Vec::new();
    scan_steam(&mut v);
    scan_epic(&mut v);
    scan_windows(&mut v);
    let st = store().lock().unwrap();
    v.extend(st.custom.iter().cloned());
    v.retain(|g| !g.name.trim().is_empty());
    v
}

fn with_meta(games: &[Game]) -> Vec<Value> {
    let st = store().lock().unwrap();
    let running = RUNNING.lock().unwrap();
    games
        .iter()
        .map(|g| {
            let m = st.meta.get(&g.id).cloned().unwrap_or_default();
            let mut v = serde_json::to_value(g).unwrap_or_default();
            v["fav"] = json!(m.fav);
            v["hidden"] = json!(m.hidden);
            v["playtime"] = json!(m.playtime.max(g.steam_playtime));
            v["last"] = json!(m.last.max(g.steam_last));
            v["running"] = json!(running.contains(&g.id));
            if !m.cover.is_empty() {
                v["cover"] = json!(m.cover);
            }
            if !m.name.is_empty() {
                v["name"] = json!(m.name);
            }
            if !g.cover_local.is_empty() {
                // a felület a "glib" protokollon kéri (convertFileSrc(id, 'glib'))
                v["cover_local"] = json!(g.id);
            }
            v
        })
        .collect()
}

/* ---------- játékidő mérés: a futó folyamatok a játékok mappáiban ---------- */
static TRACK: AtomicBool = AtomicBool::new(false);
pub fn setup(app: &tauri::App) {
    if TRACK.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.handle().clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(8));
        {
            let g = scan_all();
            *GAMES.lock().unwrap() = g;
        }
        let mut tick = 0u64;
        loop {
            let games = GAMES.lock().unwrap().clone();
            // (azonosító, minta, pontos egyezés?) – a saját .exe-vel felvett játéknál magát a programot
            // figyeljük, ne a mappáját (az lehet pl. az Asztal, amiből bármi indulhat)
            let pats: Vec<(String, String, bool)> = games
                .iter()
                .filter_map(|g| {
                    if g.platform == "custom" && g.exe.to_lowercase().ends_with(".exe") {
                        return Some((g.id.clone(), g.exe.to_lowercase(), true));
                    }
                    (g.dir.len() > 6).then(|| (g.id.clone(), g.dir.to_lowercase().trim_end_matches(['\\', '/']).to_string() + std::path::MAIN_SEPARATOR_STR, false))
                })
                .collect();
            let procs = proc_paths();
            let mut now_running = Vec::new();
            for (id, pat, exact) in &pats {
                if procs.iter().any(|p| if *exact { p == pat } else { p.starts_with(pat.as_str()) }) {
                    now_running.push(id.clone());
                }
            }
            let changed = { let r = RUNNING.lock().unwrap(); *r != now_running };
            if !now_running.is_empty() {
                let mut st = store().lock().unwrap();
                for id in &now_running {
                    let m = st.meta.entry(id.clone()).or_default();
                    m.playtime += 20;
                    m.last = now();
                }
            }
            *RUNNING.lock().unwrap() = now_running.clone();
            if changed || (!now_running.is_empty() && tick % 3 == 0) {
                save();
                let _ = app.emit("lib-running", &now_running);
            }
            tick += 1;
            std::thread::sleep(std::time::Duration::from_secs(20));
        }
    });
}
fn proc_paths() -> Vec<String> {
    #[cfg(windows)]
    {
        crate::sys::processes().into_iter().map(|(_, p)| p.to_lowercase()).collect()
    }
    #[cfg(not(windows))]
    {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let mut s = System::new();
        s.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::Always));
        s.processes().values().filter_map(|p| p.exe().map(|e| e.display().to_string().to_lowercase())).collect()
    }
}

/* ---------- "glib" protokoll: helyi borítóképek ---------- */
pub fn protocol(req: &tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let raw = req.uri().path().trim_start_matches('/');
    let id = percent_encoding::percent_decode_str(raw).decode_utf8_lossy().to_string();
    let path = GAMES.lock().unwrap().iter().find(|g| g.id == id).map(|g| g.cover_local.clone()).unwrap_or_default();
    let resp = |code: u16, ct: &str, body: Vec<u8>| tauri::http::Response::builder().status(code).header("Content-Type", ct).header("Access-Control-Allow-Origin", "*").header("Cache-Control", "max-age=3600").body(body).unwrap();
    if path.is_empty() {
        return resp(404, "text/plain", b"nincs".to_vec());
    }
    let ct = if path.to_lowercase().ends_with(".png") { "image/png" } else { "image/jpeg" };
    match std::fs::read(&path) {
        Ok(b) => resp(200, ct, b),
        Err(_) => resp(404, "text/plain", b"nincs".to_vec()),
    }
}

/* ---------- parancsok ---------- */
#[tauri::command]
pub async fn l_scan() -> Vec<Value> {
    let g = tauri::async_runtime::spawn_blocking(scan_all).await.unwrap_or_default();
    *GAMES.lock().unwrap() = g.clone();
    with_meta(&g)
}
#[tauri::command]
pub fn l_list() -> Vec<Value> {
    let g = GAMES.lock().unwrap().clone();
    with_meta(&g)
}
#[tauri::command]
pub fn l_set_meta(id: String, fav: Option<bool>, hidden: Option<bool>, cover: Option<String>, name: Option<String>) -> Result<(), String> {
    {
        let mut st = store().lock().unwrap();
        let m = st.meta.entry(id).or_default();
        if let Some(f) = fav {
            m.fav = f;
        }
        if let Some(h) = hidden {
            m.hidden = h;
        }
        if let Some(c) = cover {
            m.cover = c;
        }
        if let Some(n) = name {
            m.name = n;
        }
    }
    save();
    Ok(())
}
#[tauri::command]
pub async fn l_add_custom(name: String, exe: String) -> Result<Vec<Value>, String> {
    tauri::async_runtime::spawn_blocking(move || add_custom(name, exe)).await.map_err(|e| e.to_string())?
}
fn add_custom(name: String, exe: String) -> Result<Vec<Value>, String> {
    if !Path::new(&exe).exists() {
        return Err("a program nem található".into());
    }
    let dir = Path::new(&exe).parent().map(|p| p.display().to_string()).unwrap_or_default();
    let id = format!("custom:{}", now());
    {
        let mut st = store().lock().unwrap();
        st.custom.push(Game { id, name, platform: "custom".into(), dir, exe, ..Default::default() });
    }
    save();
    let g = scan_all();
    *GAMES.lock().unwrap() = g.clone();
    Ok(with_meta(&g))
}
#[tauri::command]
pub fn l_remove_custom(id: String) -> Result<(), String> {
    store().lock().unwrap().custom.retain(|g| g.id != id);
    save();
    GAMES.lock().unwrap().retain(|g| g.id != id);
    Ok(())
}

fn launch_game(g: &Game) -> Result<(), String> {
    if let Some(rest) = g.launch.strip_prefix("exe:") {
        let (exe, args) = rest.split_once('|').unwrap_or((rest, ""));
        let mut c = std::process::Command::new(exe);
        c.args(args.split_whitespace());
        if let Some(d) = Path::new(exe).parent() {
            c.current_dir(d);
        }
        return c.spawn().map(|_| ()).map_err(|e| e.to_string());
    }
    #[cfg(windows)]
    if let Some(rest) = g.launch.strip_prefix("xbox:") {
        let (name, app) = rest.split_once('|').unwrap_or((rest, "Game"));
        let pfn = crate::winutil::powershell(&format!("(Get-AppxPackage -Name {}).PackageFamilyName", crate::winutil::ps_quote(name)))?;
        let pfn = pfn.trim();
        if pfn.is_empty() {
            return Err("az Xbox játék nem található".into());
        }
        return std::process::Command::new("explorer.exe").arg(format!("shell:AppsFolder\\{pfn}!{app}")).spawn().map(|_| ()).map_err(|e| e.to_string());
    }
    if !g.launch.is_empty() {
        return crate::hub::open_external(&g.launch);
    }
    if !g.exe.is_empty() {
        #[cfg(target_os = "macos")]
        return std::process::Command::new("open").arg(&g.exe).spawn().map(|_| ()).map_err(|e| e.to_string());
        #[cfg(not(target_os = "macos"))]
        {
            // parancsikon, .bat, .url: a rendszer nyitja meg
            if !g.exe.to_lowercase().ends_with(".exe") {
                return crate::winutil::open_path(&g.exe);
            }
            let mut c = std::process::Command::new(&g.exe);
            if let Some(d) = Path::new(&g.exe).parent() {
                c.current_dir(d);
            }
            return c.spawn().map(|_| ()).map_err(|e| e.to_string());
        }
    }
    Err("ehhez a játékhoz nincs indítási mód".into())
}

#[tauri::command]
pub async fn l_launch(app: tauri::AppHandle, id: String, fps: Option<bool>) -> Result<(), String> {
    let g = GAMES.lock().unwrap().iter().find(|g| g.id == id).cloned().ok_or("ismeretlen játék")?;
    launch_game(&g)?;
    {
        let mut st = store().lock().unwrap();
        st.meta.entry(id).or_default().last = now();
    }
    save();
    if fps.unwrap_or(false) {
        crate::fps::set_overlay(&app, true)?;
    }
    Ok(())
}
#[tauri::command]
pub fn l_open_dir(id: String) -> Result<(), String> {
    let g = GAMES.lock().unwrap().iter().find(|g| g.id == id).cloned().ok_or("ismeretlen játék")?;
    if g.dir.is_empty() {
        return Err("ismeretlen mappa".into());
    }
    crate::winutil::open_path(&g.dir)
}
#[tauri::command]
pub fn l_open_store(id: String) -> Result<(), String> {
    if let Some(appid) = id.strip_prefix("steam:") {
        return crate::hub::open_external(&format!("steam://nav/games/details/{appid}"));
    }
    Err("csak Steam játékoknál".into())
}
/// borítókép keresése név alapján a Steam áruházban (nem Steam játékokhoz is)
#[tauri::command]
pub async fn l_cover_lookup(id: String, name: String) -> Result<String, String> {
    let clean: String = name.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace() || *c == ':' || *c == '-').collect();
    let url = format!("https://store.steampowered.com/api/storesearch/?term={}&cc=us&l=english", percent_encoding::utf8_percent_encode(clean.trim(), percent_encoding::NON_ALPHANUMERIC));
    let v = crate::winutil::get_json(&url).await?;
    let appid = v["items"].as_array().and_then(|a| a.first()).and_then(|i| i["id"].as_u64()).ok_or("nem található")?;
    let cover = format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{appid}/library_600x900.jpg");
    {
        let mut st = store().lock().unwrap();
        st.meta.entry(id).or_default().cover = cover.clone();
    }
    save();
    Ok(cover)
}
#[tauri::command]
pub async fn l_pick_exe(app: tauri::AppHandle) -> Option<String> {
    let exts: &[&str] = if cfg!(windows) { &["exe", "lnk", "bat", "url"] } else { &[] };
    crate::winutil::pick_file(&app, "Játék kiválasztása", exts).await
}
