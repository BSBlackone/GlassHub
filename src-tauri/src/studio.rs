// GlassStudio: AI kép- és videógenerálás a GlassHubban.
// Helyi mód: a stable-diffusion.cpp `sd-cli` programja (CUDA / Vulkan / CPU / Metal), a modellek a Hugging Face-ről.
// Felhő mód: fal.ai sor-API (saját kulccsal). Minden kép/videó a %LOCALAPPDATA%\Glass\studio\out mappába kerül.
// Parancsok előtagja: ai_
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::Emitter;

use crate::winutil;

/* ---------- a motor (stable-diffusion.cpp) rögzített kiadása ---------- */
// rögzített, kipróbált parancssori kapcsolókkal; frissítéskor itt kell átírni
const SD_TAG: &str = "master-920-2f88688";
const SD_REV: &str = "2f88688";
const SD_BASE: &str = "https://github.com/leejet/stable-diffusion.cpp/releases/download";

fn engine_assets(backend: &str) -> Vec<String> {
    let a = |s: &str| format!("{SD_BASE}/{SD_TAG}/{s}");
    match backend {
        "cuda" => vec![a(&format!("sd-master-{SD_REV}-bin-win-cuda12-x64.zip")), a("cudart-sd-bin-win-cu12-x64.zip")],
        "vulkan" => vec![a(&format!("sd-master-{SD_REV}-bin-win-vulkan-x64.zip"))],
        "cpu" => vec![a(&format!("sd-master-{SD_REV}-bin-win-cpu-x64.zip"))],
        "metal" => vec![a(&format!("sd-master-{SD_REV}-bin-Darwin-macOS-26.6.2-arm64.zip"))],
        _ => vec![],
    }
}
fn backends() -> Vec<&'static str> {
    if cfg!(windows) {
        vec!["cuda", "vulkan", "cpu"]
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        vec!["metal"]
    } else {
        vec![]
    }
}

/* ---------- modellek ---------- */
struct MFile {
    role: &'static str,
    // (Hugging Face tároló, minta). A minta "a|b" alakban: a fájlnév minden részt tartalmazza; különben pontos fájlnév.
    cands: &'static [(&'static str, &'static str)],
}
struct Model {
    id: &'static str,
    kind: &'static str, // image | video
    name: &'static str,
    desc: &'static str,
    gb: f32,
    min_vram: u32,
    files: &'static [MFile],
    // alapbeállítások: szélesség, magasság, lépések, cfg, képkockák, fps
    w: u32,
    h: u32,
    steps: u32,
    cfg: f32,
    frames: u32,
    fps: u32,
    i2v: bool,
    extra: &'static [&'static str],
}
const VAE_FLUX: MFile = MFile { role: "vae", cands: &[("Comfy-Org/z_image_turbo", "ae.safetensors"), ("black-forest-labs/FLUX.1-schnell", "ae.safetensors")] };
const UMT5: MFile = MFile { role: "t5xxl", cands: &[("city96/umt5-xxl-encoder-gguf", "q4_k_m|.gguf")] };
const WAN_NEG: &str = "色调艳丽，过曝，静态，细节模糊不清，字幕，风格，作品，画作，画面，静止，整体发灰，最差质量，低质量，JPEG压缩残留，丑陋的，残缺的，多余的手指，画得不好的手部，画得不好的脸部，畸形的，毁容的，形态畸形的肢体，手指融合，静止不动的画面，杂乱的背景，三条腿，背景人很多，倒着走";

static MODELS: &[Model] = &[
    Model {
        id: "zimage",
        kind: "image",
        name: "Z-Image Turbo",
        desc: "Gyors, fotórealisztikus és szöveget is jól ír. 8 lépés, 6+ GB VRAM.",
        gb: 6.5,
        min_vram: 6,
        files: &[
            MFile { role: "diffusion", cands: &[("leejet/Z-Image-Turbo-GGUF", "q4_0|.gguf"), ("leejet/Z-Image-Turbo-GGUF", "q4_k|.gguf")] },
            MFile { role: "llm", cands: &[("unsloth/Qwen3-4B-Instruct-2507-GGUF", "q4_k_m|.gguf")] },
            VAE_FLUX,
        ],
        w: 1024,
        h: 1024,
        steps: 8,
        cfg: 1.0,
        frames: 0,
        fps: 0,
        i2v: false,
        extra: &["--diffusion-fa"],
    },
    Model {
        id: "flux-schnell",
        kind: "image",
        name: "FLUX.1 schnell",
        desc: "Sokoldalú, művészi stílusokhoz is jó. 4 lépés, 8 GB VRAM.",
        gb: 10.0,
        min_vram: 8,
        files: &[
            MFile { role: "diffusion", cands: &[("leejet/FLUX.1-schnell-gguf", "q4_0|.gguf"), ("city96/FLUX.1-schnell-gguf", "q4_0|.gguf")] },
            MFile { role: "clip_l", cands: &[("comfyanonymous/flux_text_encoders", "clip_l.safetensors")] },
            MFile { role: "t5xxl", cands: &[("city96/t5-v1_1-xxl-encoder-gguf", "q4_k_m|.gguf")] },
            VAE_FLUX,
        ],
        w: 1024,
        h: 1024,
        steps: 4,
        cfg: 1.0,
        frames: 0,
        fps: 0,
        i2v: false,
        extra: &["--sampling-method", "euler", "--clip-on-cpu", "--diffusion-fa"],
    },
    Model {
        id: "wan21-1.3b",
        kind: "video",
        name: "Wan 2.1 (1.3B)",
        desc: "Könnyű videómodell: 2 mp-es 480p klipek szövegből, 8 GB VRAM-on is.",
        gb: 6.3,
        min_vram: 6,
        files: &[
            MFile { role: "diffusion", cands: &[("Comfy-Org/Wan_2.1_ComfyUI_repackaged", "wan2.1_t2v_1.3B_fp16.safetensors")] },
            MFile { role: "vae", cands: &[("Comfy-Org/Wan_2.1_ComfyUI_repackaged", "wan_2.1_vae.safetensors")] },
            UMT5,
        ],
        w: 832,
        h: 480,
        steps: 20,
        cfg: 6.0,
        frames: 33,
        fps: 16,
        i2v: false,
        extra: &["--flow-shift", "3.0", "--sampling-method", "euler", "--diffusion-fa"],
    },
    Model {
        id: "wan22-5b",
        kind: "video",
        name: "Wan 2.2 (5B)",
        desc: "Jobb minőségű videó szövegből vagy egy képből indítva. Lassabb, 8 GB VRAM.",
        gb: 7.5,
        min_vram: 8,
        files: &[
            MFile { role: "diffusion", cands: &[("QuantStack/Wan2.2-TI2V-5B-GGUF", "q4_k_m|.gguf")] },
            MFile { role: "vae", cands: &[("Comfy-Org/Wan_2.2_ComfyUI_Repackaged", "wan2.2_vae.safetensors")] },
            UMT5,
        ],
        w: 832,
        h: 480,
        steps: 20,
        cfg: 6.0,
        frames: 49,
        fps: 24,
        i2v: true,
        extra: &["--flow-shift", "3.0", "--sampling-method", "euler", "--diffusion-fa"],
    },
];

/* ---------- mappák, beállítások ---------- */
fn base() -> PathBuf {
    winutil::glass_dir("studio")
}
fn engine_dir() -> PathBuf {
    base().join("engine")
}
fn files_dir() -> PathBuf {
    base().join("models")
}
fn out_dir() -> PathBuf {
    base().join("out")
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
struct Settings {
    backend: String,
    fal_key: String,
    low_vram: Option<bool>,
    threads: u32,
    no_translate: bool,
}
fn settings_path() -> PathBuf {
    base().join("settings.json")
}
fn settings() -> Settings {
    winutil::load_json(&settings_path())
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
struct EngineInfo {
    backend: String,
    tag: String,
    exe: String,
}
fn engine_info() -> Option<EngineInfo> {
    let e: EngineInfo = winutil::load_json(&engine_dir().join("engine.json"));
    if e.exe.is_empty() || !Path::new(&e.exe).exists() {
        return None;
    }
    Some(e)
}

/// a modell feloldott fájljai (szerep -> fájlnév, méret)
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
struct Manifest {
    files: Vec<(String, String, u64)>,
}
fn manifest_path(id: &str) -> PathBuf {
    files_dir().join(format!("{id}.json"))
}
fn manifest(id: &str) -> Option<Manifest> {
    let m: Manifest = winutil::load_json(&manifest_path(id));
    if m.files.is_empty() {
        None
    } else {
        Some(m)
    }
}
fn installed(id: &str) -> bool {
    manifest(id).map(|m| m.files.iter().all(|(_, f, s)| std::fs::metadata(files_dir().join(f)).map(|x| x.len() == *s).unwrap_or(false))).unwrap_or(false)
}

struct Gpu {
    name: String,
    vendor: String,
    vram_gb: f64,
}
fn gpu() -> Option<Gpu> {
    crate::status::gpu::adapters()
        .into_iter()
        .map(|a| Gpu {
            name: a["name"].as_str().unwrap_or("").to_string(),
            vendor: a["vendor"].as_str().unwrap_or("").to_string(),
            vram_gb: a["vram"].as_u64().unwrap_or(0) as f64 / 1_073_741_824.0,
        })
        .max_by(|a, b| a.vram_gb.partial_cmp(&b.vram_gb).unwrap_or(std::cmp::Ordering::Equal))
}
fn suggested_backend(g: &Option<Gpu>) -> &'static str {
    if cfg!(target_os = "macos") {
        return if cfg!(target_arch = "aarch64") { "metal" } else { "" };
    }
    match g.as_ref().map(|g| g.vendor.as_str()) {
        Some("NVIDIA") => "cuda",
        Some("AMD") | Some("Intel") => "vulkan",
        _ => "cpu",
    }
}

/* ---------- állapot ---------- */
static BUSY: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
static CHILD: Mutex<Option<u32>> = Mutex::new(None);

#[tauri::command]
pub fn ai_state() -> Value {
    let g = gpu();
    let s = settings();
    let low = s.low_vram.unwrap_or_else(|| g.as_ref().map(|g| g.vram_gb > 0.5 && g.vram_gb < 11.0).unwrap_or(true));
    let models: Vec<Value> = MODELS
        .iter()
        .map(|m| {
            json!({ "id": m.id, "kind": m.kind, "name": m.name, "desc": m.desc, "gb": m.gb, "min_vram": m.min_vram,
                "installed": installed(m.id), "w": m.w, "h": m.h, "steps": m.steps, "cfg": m.cfg, "frames": m.frames, "fps": m.fps, "i2v": m.i2v })
        })
        .collect();
    let e = engine_info();
    json!({
        "engine": e.as_ref().map(|e| json!({ "backend": e.backend, "tag": e.tag, "current": e.tag == SD_TAG })),
        "backends": backends(),
        "suggested": suggested_backend(&g),
        "gpu": g.as_ref().map(|g| json!({ "name": g.name, "vendor": g.vendor, "vram": (g.vram_gb * 10.0).round() / 10.0 })),
        "models": models,
        "settings": { "backend": s.backend, "has_key": !s.fal_key.is_empty(), "low_vram": low, "threads": s.threads, "translate": !s.no_translate },
        "busy": BUSY.load(Ordering::SeqCst),
        "dir": base().display().to_string(),
    })
}

#[tauri::command]
pub fn ai_set_settings(fal_key: Option<String>, low_vram: Option<bool>, threads: Option<u32>, translate: Option<bool>) -> Result<(), String> {
    let mut s = settings();
    if let Some(t) = translate {
        s.no_translate = !t;
    }
    if let Some(k) = fal_key {
        s.fal_key = k.trim().to_string();
    }
    if let Some(l) = low_vram {
        s.low_vram = Some(l);
    }
    if let Some(t) = threads {
        s.threads = t.min(128);
    }
    winutil::save_json(&settings_path(), &s)
}

/* ---------- letöltés (folytatható, haladásjelzéssel) ---------- */
fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().user_agent("GlassHub-Studio").build().map_err(|e| e.to_string())
}

async fn download(app: &tauri::AppHandle, id: &str, label: &str, url: &str, dst: &Path, size: u64) -> Result<(), String> {
    use futures_util::StreamExt;
    if size > 0 && std::fs::metadata(dst).map(|m| m.len() == size).unwrap_or(false) {
        return Ok(());
    }
    if let Some(d) = dst.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let part = PathBuf::from(format!("{}.part", dst.display()));
    let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    let mut req = client()?.get(url);
    if have > 0 && (size == 0 || have < size) {
        req = req.header("Range", format!("bytes={have}-"));
    }
    let resp = req.send().await.map_err(|e| format!("letöltési hiba: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("letöltési hiba ({label}): HTTP {}", resp.status().as_u16()));
    }
    let resume = resp.status().as_u16() == 206;
    let total = if size > 0 { size } else { resp.content_length().map(|l| l + if resume { have } else { 0 }).unwrap_or(0) };
    let mut got = if resume { have } else { 0 };
    let mut f = std::fs::OpenOptions::new().create(true).write(true).append(resume).truncate(!resume).open(&part).map_err(|e| e.to_string())?;
    let mut stream = resp.bytes_stream();
    let mut last = std::time::Instant::now();
    while let Some(chunk) = stream.next().await {
        if CANCEL.load(Ordering::SeqCst) {
            return Err("megszakítva".into());
        }
        let chunk = chunk.map_err(|e| format!("letöltési hiba: {e}"))?;
        f.write_all(&chunk).map_err(|e| e.to_string())?;
        got += chunk.len() as u64;
        if last.elapsed().as_millis() > 200 {
            last = std::time::Instant::now();
            let _ = app.emit("ai-dl", json!({ "id": id, "label": label, "got": got, "total": total }));
        }
    }
    drop(f);
    if size > 0 && got != size {
        return Err(format!("hiányos letöltés: {label} – próbáld újra (folytatja)"));
    }
    std::fs::rename(&part, dst).map_err(|e| e.to_string())
}

/* ---------- motor telepítése ---------- */
#[tauri::command]
pub async fn ai_install_engine(app: tauri::AppHandle, backend: String) -> Result<Value, String> {
    if !backends().contains(&backend.as_str()) {
        return Err("ezen a gépen nem érhető el ez a motor".into());
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("épp dolgozik egy másik feladat".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    let r = install_engine(&app, &backend).await;
    BUSY.store(false, Ordering::SeqCst);
    r?;
    let mut s = settings();
    s.backend = backend;
    winutil::save_json(&settings_path(), &s)?;
    Ok(ai_state())
}

async fn install_engine(app: &tauri::AppHandle, backend: &str) -> Result<(), String> {
    let tmp = base().join("dl");
    let dir = engine_dir().join(backend);
    let assets = engine_assets(backend);
    let n = assets.len();
    let mut zips = vec![];
    for (i, url) in assets.iter().enumerate() {
        let name = url.rsplit('/').next().unwrap_or("engine.zip").to_string();
        let dst = tmp.join(&name);
        download(app, "engine", &format!("Motor ({}/{n})", i + 1), url, &dst, 0).await?;
        zips.push(dst);
    }
    let _ = app.emit("ai-dl", json!({ "id": "engine", "label": "Kicsomagolás…", "got": 1, "total": 1 }));
    let dir2 = dir.clone();
    let exe = tauri::async_runtime::spawn_blocking(move || -> Result<PathBuf, String> {
        let _ = std::fs::remove_dir_all(&dir2);
        std::fs::create_dir_all(&dir2).map_err(|e| e.to_string())?;
        for z in &zips {
            unzip(z, &dir2)?;
        }
        let exe_name = if cfg!(windows) { "sd-cli.exe" } else { "sd-cli" };
        let exe = find_file(&dir2, exe_name).ok_or("a letöltött csomagban nincs sd-cli")?;
        // a CUDA futtatókönyvtár DLL-jei a program mellé kellenek
        let exe_dir = exe.parent().unwrap().to_path_buf();
        for f in walk(&dir2) {
            let lib = f.extension().map(|e| e == "dll" || e == "dylib").unwrap_or(false);
            if lib && f.parent() != Some(exe_dir.as_path()) {
                let to = exe_dir.join(f.file_name().unwrap());
                if !to.exists() {
                    let _ = std::fs::copy(&f, &to);
                }
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755));
        }
        for z in &zips {
            let _ = std::fs::remove_file(z);
        }
        Ok(exe)
    })
    .await
    .map_err(|e| e.to_string())??;
    winutil::save_json(&engine_dir().join("engine.json"), &EngineInfo { backend: backend.into(), tag: SD_TAG.into(), exe: exe.display().to_string() })
}

fn unzip(z: &Path, to: &Path) -> Result<(), String> {
    let f = std::fs::File::open(z).map_err(|e| e.to_string())?;
    let mut a = zip::ZipArchive::new(f).map_err(|e| format!("sérült csomag: {e}"))?;
    for i in 0..a.len() {
        let mut e = a.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = e.enclosed_name() else { continue };
        let p = to.join(rel);
        if e.is_dir() {
            let _ = std::fs::create_dir_all(&p);
            continue;
        }
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let mut out = std::fs::File::create(&p).map_err(|e| e.to_string())?;
        std::io::copy(&mut e, &mut out).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        if let Some(mode) = e.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode));
        }
    }
    Ok(())
}
fn walk(d: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut st = vec![d.to_path_buf()];
    while let Some(x) = st.pop() {
        if let Ok(rd) = std::fs::read_dir(&x) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    st.push(p);
                } else {
                    out.push(p);
                }
            }
        }
    }
    out
}
fn find_file(d: &Path, name: &str) -> Option<PathBuf> {
    walk(d).into_iter().filter(|p| p.file_name().map(|n| n.to_string_lossy().eq_ignore_ascii_case(name)).unwrap_or(false)).min_by_key(|p| p.components().count())
}

/* ---------- modellek letöltése ---------- */
fn matches(file: &str, pat: &str) -> bool {
    let f = file.to_lowercase();
    if pat.contains('|') {
        pat.split('|').all(|p| f.contains(&p.to_lowercase()))
    } else {
        f == pat.to_lowercase()
    }
}

/// a minta szerinti fájl megkeresése a Hugging Face tárolóban: (útvonal, méret)
async fn resolve(repo: &str, pat: &str) -> Result<Option<(String, u64)>, String> {
    let url = format!("https://huggingface.co/api/models/{repo}/tree/main?recursive=true");
    let r = client()?.get(&url).send().await.map_err(|e| format!("Hugging Face: {e}"))?;
    if !r.status().is_success() {
        return Ok(None);
    }
    let b = r.bytes().await.map_err(|e| e.to_string())?;
    let list: Vec<Value> = serde_json::from_slice(&b).unwrap_or_default();
    let mut hits: Vec<(String, u64)> = list
        .iter()
        .filter(|x| x["type"] == "file")
        .filter_map(|x| {
            let p = x["path"].as_str()?;
            let name = p.rsplit('/').next()?;
            let size = x["lfs"]["size"].as_u64().or(x["size"].as_u64())?;
            matches(name, pat).then(|| (p.to_string(), size))
        })
        .collect();
    hits.sort_by_key(|(p, _)| p.len());
    Ok(hits.into_iter().next())
}

#[tauri::command]
pub async fn ai_model_get(app: tauri::AppHandle, id: String) -> Result<Value, String> {
    let m = MODELS.iter().find(|m| m.id == id).ok_or("ismeretlen modell")?;
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("épp dolgozik egy másik feladat".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    let r = model_get(&app, m).await;
    BUSY.store(false, Ordering::SeqCst);
    r?;
    Ok(ai_state())
}

async fn model_get(app: &tauri::AppHandle, m: &Model) -> Result<(), String> {
    let mut man = Manifest::default();
    let mut todo = vec![];
    for f in m.files {
        let _ = app.emit("ai-dl", json!({ "id": m.id, "label": "Fájlok keresése…", "got": 0, "total": 0 }));
        let mut found = None;
        for (repo, pat) in f.cands {
            if let Some((path, size)) = resolve(repo, pat).await? {
                found = Some((repo.to_string(), path, size));
                break;
            }
        }
        let (repo, path, size) = found.ok_or_else(|| format!("nem találom a(z) {} fájlt a Hugging Face-en", f.role))?;
        let name = path.rsplit('/').next().unwrap().to_string();
        man.files.push((f.role.to_string(), name.clone(), size));
        todo.push((format!("https://huggingface.co/{repo}/resolve/main/{path}"), name, size));
    }
    let n = todo.len();
    for (i, (url, name, size)) in todo.iter().enumerate() {
        download(app, m.id, &format!("{} ({}/{n})", name, i + 1), url, &files_dir().join(name), *size).await?;
    }
    winutil::save_json(&manifest_path(m.id), &man)
}

#[tauri::command]
pub fn ai_model_del(id: String) -> Result<Value, String> {
    let Some(man) = manifest(&id) else { return Ok(ai_state()) };
    // a más modellek által is használt fájlok (pl. közös VAE) maradnak
    let others: Vec<String> = MODELS.iter().filter(|m| m.id != id).filter_map(|m| manifest(m.id)).flat_map(|m| m.files.into_iter().map(|f| f.1)).collect();
    for (_, f, _) in &man.files {
        if !others.contains(f) {
            let _ = std::fs::remove_file(files_dir().join(f));
            let _ = std::fs::remove_file(files_dir().join(format!("{f}.part")));
        }
    }
    let _ = std::fs::remove_file(manifest_path(&id));
    Ok(ai_state())
}

#[tauri::command]
pub fn ai_cancel() {
    CANCEL.store(true, Ordering::SeqCst);
    if let Some(pid) = CHILD.lock().unwrap().take() {
        kill(pid);
    }
}
fn kill(pid: u32) {
    #[cfg(windows)]
    {
        let _ = winutil::hidden(std::process::Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"])).status();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
}

/* ---------- generálás ---------- */
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct GenReq {
    model: String,
    prompt: String,
    negative: String,
    width: u32,
    height: u32,
    steps: u32,
    cfg: f32,
    seed: i64,
    frames: u32,
    init_image: String,
    strength: f32,
    style: String,
}

fn new_seed() -> i64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    ((t.as_nanos() as u64 ^ (std::process::id() as u64).rotate_left(32)) % 2_147_483_647) as i64
}
fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

#[tauri::command]
pub async fn ai_generate(app: tauri::AppHandle, req: GenReq) -> Result<Value, String> {
    let m = MODELS.iter().find(|m| m.id == req.model).ok_or("ismeretlen modell")?;
    let eng = engine_info().ok_or("előbb telepítsd a helyi motort (Modellek fül)")?;
    let man = manifest(m.id).filter(|_| installed(m.id)).ok_or("ez a modell még nincs letöltve (Modellek fül)")?;
    if req.prompt.trim().is_empty() {
        return Err("írd le, mit szeretnél látni".into());
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("épp dolgozik egy másik feladat".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    // a helyi modellek (FLUX, Wan) angolul értenek: a leírást lefordítjuk, a feliratokat érintetlenül hagyjuk
    let mut tr = (req.prompt.clone(), req.negative.clone(), None::<String>);
    if !settings().no_translate {
        let _ = app.emit("ai-prog", json!({ "phase": "load", "text": "Leírás fordítása angolra…" }));
        if let Some(p) = to_english(&req.prompt).await {
            tr.2 = Some(p.clone());
            tr.0 = p;
        }
        if !req.negative.trim().is_empty() {
            if let Some(n) = to_english(&req.negative).await {
                tr.1 = n;
            }
        }
    }
    let app2 = app.clone();
    let r = tauri::async_runtime::spawn_blocking(move || run_local(&app2, m, &eng, &man, req, tr)).await.map_err(|e| e.to_string());
    BUSY.store(false, Ordering::SeqCst);
    r?
}

fn run_local(app: &tauri::AppHandle, m: &Model, eng: &EngineInfo, man: &Manifest, req: GenReq, tr: (String, String, Option<String>)) -> Result<Value, String> {
    let s = settings();
    let low = s.low_vram.unwrap_or_else(|| gpu().map(|g| g.vram_gb > 0.5 && g.vram_gb < 11.0).unwrap_or(true));
    let video = m.kind == "video";
    let seed = if req.seed < 0 { new_seed() } else { req.seed };
    let w = if req.width >= 64 { req.width / 16 * 16 } else { m.w };
    let h = if req.height >= 64 { req.height / 16 * 16 } else { m.h };
    let steps = if req.steps > 0 { req.steps.min(150) } else { m.steps };
    let cfg = if req.cfg > 0.0 { req.cfg } else { m.cfg };
    let frames = if req.frames > 0 { req.frames.min(161) } else { m.frames };
    std::fs::create_dir_all(out_dir()).map_err(|e| e.to_string())?;
    let stem = format!("{}-{}", stamp(), m.id);
    let out = out_dir().join(format!("{stem}.{}", if video { "webm" } else { "png" }));

    let mut a: Vec<String> = vec![];
    if video {
        a.extend(["-M".into(), "vid_gen".into()]);
    }
    for (role, file, _) in &man.files {
        let flag = match role.as_str() {
            "diffusion" => "--diffusion-model",
            "vae" => "--vae",
            "llm" => "--llm",
            "t5xxl" => "--t5xxl",
            "clip_l" => "--clip_l",
            _ => continue,
        };
        a.push(flag.into());
        a.push(files_dir().join(file).display().to_string());
    }
    // a leírás UTF-8 fájlban megy át: a Windows parancssor az ékezeteket a helyi kódlapra rontaná
    let pf = out_dir().join(format!(".{stem}.prompt.txt"));
    std::fs::write(&pf, tr.0.as_bytes()).map_err(|e| e.to_string())?;
    a.extend(["--prompt-file".into(), pf.display().to_string()]);
    let neg = if !tr.1.trim().is_empty() { tr.1.clone() } else if video { WAN_NEG.into() } else { String::new() };
    let nf = out_dir().join(format!(".{stem}.neg.txt"));
    if !neg.is_empty() {
        std::fs::write(&nf, neg.as_bytes()).map_err(|e| e.to_string())?;
        a.extend(["--negative-prompt-file".into(), nf.display().to_string()]);
    }
    a.extend([
        "-W".into(), w.to_string(), "-H".into(), h.to_string(), "--steps".into(), steps.to_string(),
        "--cfg-scale".into(), format!("{cfg}"), "--seed".into(), seed.to_string(), "-o".into(), out.display().to_string(),
    ]);
    if video {
        a.extend(["--video-frames".into(), frames.to_string(), "--fps".into(), m.fps.to_string()]);
    }
    if !req.init_image.is_empty() && Path::new(&req.init_image).exists() {
        a.extend(["--init-img".into(), req.init_image.clone()]);
        if !video {
            let st = if req.strength > 0.0 { req.strength.min(1.0) } else { 0.75 };
            a.extend(["--strength".into(), format!("{st}")]);
        }
    }
    a.extend(m.extra.iter().map(|x| x.to_string()));
    if low {
        a.extend(["--offload-to-cpu".into(), "--vae-tiling".into()]);
    }
    if s.threads > 0 {
        a.extend(["--threads".into(), s.threads.to_string()]);
    }

    let exe = PathBuf::from(&eng.exe);
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(&a).current_dir(exe.parent().unwrap()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).stdin(std::process::Stdio::null());
    winutil::hidden(&mut cmd);
    log::info!("studio: {} {}x{} {} lépés, seed {seed}", m.id, w, h, steps);
    let t0 = std::time::Instant::now();
    let _ = app.emit("ai-prog", json!({ "phase": "load", "text": "Modell betöltése…" }));
    let mut child = cmd.spawn().map_err(|e| format!("a motor nem indul: {e}"))?;
    *CHILD.lock().unwrap() = Some(child.id());
    let tail = std::sync::Arc::new(Mutex::new(std::collections::VecDeque::<String>::new()));
    let mut readers = vec![];
    let outs: Vec<Box<dyn Read + Send>> = vec![Box::new(child.stdout.take().unwrap()), Box::new(child.stderr.take().unwrap())];
    for r in outs {
        let app = app.clone();
        let tail = tail.clone();
        readers.push(std::thread::spawn(move || read_progress(r, &app, &tail, video)));
    }
    let st = child.wait().map_err(|e| e.to_string())?;
    for r in readers {
        let _ = r.join();
    }
    CHILD.lock().unwrap().take();
    let _ = std::fs::remove_file(&pf);
    let _ = std::fs::remove_file(&nf);
    if CANCEL.load(Ordering::SeqCst) {
        let _ = std::fs::remove_file(&out);
        return Err("megszakítva".into());
    }
    // a motor más kiterjesztéssel is menthet (pl. .avi, ha nincs webm támogatás)
    let produced = if out.exists() {
        Some(out.clone())
    } else {
        std::fs::read_dir(out_dir()).ok().and_then(|rd| rd.flatten().map(|e| e.path()).find(|p| p.file_stem().map(|s| s.to_string_lossy().starts_with(&stem)).unwrap_or(false) && p.extension().map(|e| e != "json").unwrap_or(false)))
    };
    let Some(file) = produced else {
        let t: Vec<String> = tail.lock().unwrap().iter().cloned().collect();
        log::warn!("studio hiba ({st}): {}", t.join(" | "));
        return Err(explain(&t, st.code()));
    };
    let meta = json!({
        "file": file.file_name().unwrap().to_string_lossy(), "kind": m.kind, "source": "local", "model": m.id, "model_name": m.name,
        "prompt": req.prompt, "prompt_en": tr.2, "style": req.style, "negative": req.negative, "seed": seed, "width": w, "height": h, "steps": steps, "cfg": cfg,
        "frames": if video { frames } else { 0 }, "fps": if video { m.fps } else { 0 }, "secs": t0.elapsed().as_secs(), "time": chrono::Local::now().timestamp(),
    });
    save_meta(&file, &meta)?;
    Ok(meta)
}

/// a motor kimenetéből haladás (lépés / összes) és szakasz
fn read_progress(mut r: Box<dyn Read + Send>, app: &tauri::AppHandle, tail: &Mutex<std::collections::VecDeque<String>>, video: bool) {
    let mut buf = [0u8; 4096];
    let mut line = Vec::<u8>::new();
    let mut phase = "load";
    let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        for &b in &buf[..n] {
            if b != b'\r' && b != b'\n' {
                line.push(b);
                continue;
            }
            if line.is_empty() {
                continue;
            }
            let l = String::from_utf8_lossy(&line).trim().to_string();
            line.clear();
            let low = l.to_lowercase();
            if let Some((step, total, rate)) = parse_bar(&l) {
                if last.elapsed().as_millis() > 120 || step == total {
                    last = std::time::Instant::now();
                    let text = match phase {
                        "sample" => if video { "Videó generálása" } else { "Kép generálása" },
                        "decode" => "Dekódolás",
                        _ => "Modell betöltése",
                    };
                    let _ = app.emit("ai-prog", json!({ "phase": phase, "text": text, "step": step, "total": total, "rate": rate }));
                }
                continue;
            }
            let np = if low.contains("sampling") || low.contains("generating") || low.contains("denois") {
                "sample"
            } else if low.contains("decod") {
                "decode"
            } else if low.contains("save") || low.contains("saving") {
                "save"
            } else {
                phase
            };
            if np != phase {
                phase = np;
                let text = match phase {
                    "sample" => if video { "Videó generálása…" } else { "Kép generálása…" },
                    "decode" => "Dekódolás…",
                    "save" => "Mentés…",
                    _ => "Modell betöltése…",
                };
                let _ = app.emit("ai-prog", json!({ "phase": phase, "text": text }));
            }
            let mut t = tail.lock().unwrap();
            t.push_back(l);
            if t.len() > 40 {
                t.pop_front();
            }
        }
    }
}
/// "|=====>   | 3/20 - 1.23s/it" → (3, 20, "1.23s/it")
fn parse_bar(l: &str) -> Option<(u32, u32, String)> {
    if !l.contains('|') || !(l.contains("s/it") || l.contains("it/s")) {
        return None;
    }
    let after = l.rsplit('|').next()?.trim();
    let mut it = after.split_whitespace();
    let frac = it.next()?;
    let (a, b) = frac.split_once('/')?;
    let rate = after.split(" - ").nth(1).unwrap_or("").trim().to_string();
    Some((a.parse().ok()?, b.parse().ok()?, rate))
}
fn explain(tail: &[String], code: Option<i32>) -> String {
    let all = tail.join("\n").to_lowercase();
    if all.contains("out of memory") || all.contains("cudamalloc") || all.contains("failed to allocate") || all.contains("erroroutofdevicememory") {
        return "elfogyott a videómemória – kapcsold be a „Kevés VRAM” módot, vagy válassz kisebb méretet / kevesebb képkockát".into();
    }
    if all.contains("cuda driver version is insufficient") || all.contains("no cuda-capable") {
        return "a CUDA motorhoz frissebb NVIDIA illesztő kell – frissítsd, vagy telepítsd a Vulkan motort".into();
    }
    let last = tail.iter().rev().find(|l| l.to_lowercase().contains("error")).or(tail.last()).cloned().unwrap_or_default();
    format!("a generálás nem sikerült (kód: {}). {}", code.map(|c| c.to_string()).unwrap_or("?".into()), last.chars().take(300).collect::<String>())
}

fn save_meta(file: &Path, meta: &Value) -> Result<(), String> {
    std::fs::write(file.with_extension(format!("{}.json", file.extension().unwrap_or_default().to_string_lossy())), serde_json::to_vec_pretty(meta).unwrap()).map_err(|e| e.to_string())
}

/* ---------- fordítás angolra (a feliratok érintetlenül maradnak) ---------- */
/// az idézőjeles részek és a csupa nagybetűs szavak (pl. HÓ A HÁZON) a képen megjelenő feliratok
fn split_literals(s: &str) -> (String, Vec<String>) {
    let mut lits = vec![];
    let mut rest = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let close = |c: char| match c { '"' => Some('"'), '„' => Some('”'), '“' => Some('”'), '«' => Some('»'), _ => None };
    while i < chars.len() {
        if let Some(cl) = close(chars[i]) {
            if let Some(j) = chars[i + 1..].iter().position(|&c| c == cl || (cl == '”' && c == '"')) {
                let lit: String = chars[i + 1..i + 1 + j].iter().collect();
                if !lit.trim().is_empty() {
                    lits.push(lit.trim().to_string());
                }
                i += j + 2;
                continue;
            }
        }
        rest.push(chars[i]);
        i += 1;
    }
    // csupa nagybetűs szósorozatok
    let caps = |w: &str| {
        let l: Vec<char> = w.chars().filter(|c| c.is_alphabetic()).collect();
        !l.is_empty() && l.iter().all(|c| c.is_uppercase())
    };
    let words: Vec<&str> = rest.split_whitespace().collect();
    let mut out: Vec<String> = vec![];
    let mut k = 0;
    while k < words.len() {
        if caps(words[k]) {
            let mut e = k;
            while e + 1 < words.len() && caps(words[e + 1]) {
                e += 1;
            }
            let run: Vec<&str> = words[k..=e].iter().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).collect();
            let letters: usize = run.iter().map(|w| w.chars().filter(|c| c.is_alphabetic()).count()).sum();
            if letters >= 3 && run.iter().any(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2) {
                lits.push(run.join(" "));
                // a vessző/pont megmarad
                if let Some(p) = words[e].chars().last().filter(|c| matches!(c, ',' | '.' | ';')) {
                    out.push(p.to_string());
                }
                k = e + 1;
                continue;
            }
        }
        out.push(words[k].to_string());
        k += 1;
    }
    (out.join(" "), lits)
}

async fn translate(text: &str) -> Option<(String, String)> {
    if text.trim().is_empty() {
        return None;
    }
    let url = format!("https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl=en&dt=t&q={}", percent_encoding::utf8_percent_encode(text, percent_encoding::NON_ALPHANUMERIC));
    let r = client().ok()?.get(&url).timeout(std::time::Duration::from_secs(8)).send().await.ok()?;
    if !r.status().is_success() {
        return None;
    }
    let v: Value = serde_json::from_slice(&r.bytes().await.ok()?).ok()?;
    let out: String = v[0].as_array()?.iter().filter_map(|x| x[0].as_str()).collect();
    let lang = v[2].as_str().unwrap_or("").to_string();
    (!out.trim().is_empty()).then_some((out, lang))
}

/// angol fordítás; None, ha már angol, vagy nem sikerült (akkor az eredeti megy tovább)
async fn to_english(text: &str) -> Option<String> {
    let (rest, lits) = split_literals(text);
    let (en, lang) = translate(&rest).await?;
    if lang == "en" && lits.is_empty() {
        return None;
    }
    let mut p = en.trim().trim_end_matches(['.', ',']).to_string();
    for l in &lits {
        p.push_str(&format!(", with the text \"{l}\" written on it"));
    }
    Some(p)
}

/* ---------- felhő: fal.ai ---------- */
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct CloudReq {
    endpoint: String,
    kind: String,
    prompt: String,
    negative: String,
    width: u32,
    height: u32,
    seed: i64,
    init_image: String,
    duration: u32,
    aspect: String,
    style: String,
}

fn data_uri(p: &str) -> Result<String, String> {
    let b = std::fs::read(p).map_err(|e| format!("a kép nem olvasható: {e}"))?;
    if b.len() > 12_000_000 {
        return Err("a kiindulókép túl nagy (max. 12 MB)".into());
    }
    let mime = if p.to_lowercase().ends_with(".png") { "image/png" } else if p.to_lowercase().ends_with(".webp") { "image/webp" } else { "image/jpeg" };
    Ok(format!("data:{mime};base64,{}", winutil::b64(&b)))
}
/// az első média-URL a válaszban (images[0].url, video.url, …)
fn find_url(v: &Value) -> Option<String> {
    match v {
        Value::Object(o) => {
            if let Some(Value::String(u)) = o.get("url") {
                if u.starts_with("https://") || u.starts_with("data:") {
                    return Some(u.clone());
                }
            }
            for k in ["video", "images", "image", "videos", "output"] {
                if let Some(u) = o.get(k).and_then(find_url) {
                    return Some(u);
                }
            }
            o.values().find_map(find_url)
        }
        Value::Array(a) => a.iter().find_map(find_url),
        _ => None,
    }
}

#[tauri::command]
pub async fn ai_cloud(app: tauri::AppHandle, req: CloudReq) -> Result<Value, String> {
    let key = settings().fal_key;
    if key.is_empty() {
        return Err("add meg a fal.ai kulcsodat a Beállításokban".into());
    }
    let ep = req.endpoint.trim().trim_matches('/').to_string();
    if ep.is_empty() || !ep.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.')) || ep.contains("..") {
        return Err("érvénytelen modell azonosító".into());
    }
    if req.prompt.trim().is_empty() {
        return Err("írd le, mit szeretnél látni".into());
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("épp dolgozik egy másik feladat".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    let r = cloud(&app, &key, &ep, req).await;
    BUSY.store(false, Ordering::SeqCst);
    r
}

async fn cloud(app: &tauri::AppHandle, key: &str, ep: &str, req: CloudReq) -> Result<Value, String> {
    let video = req.kind == "video";
    let mut body = json!({ "prompt": req.prompt });
    if !req.negative.trim().is_empty() {
        body["negative_prompt"] = json!(req.negative);
    }
    if req.seed >= 0 {
        body["seed"] = json!(req.seed);
    }
    if !video && req.width >= 256 && req.height >= 256 {
        body["image_size"] = json!({ "width": req.width, "height": req.height });
        body["num_images"] = json!(1);
    }
    if video && !req.aspect.is_empty() && req.init_image.is_empty() {
        body["aspect_ratio"] = json!(req.aspect);
    }
    if video && req.duration > 0 {
        body["duration"] = json!(req.duration.to_string());
    }
    if !req.init_image.is_empty() {
        body["image_url"] = json!(data_uri(&req.init_image)?);
    }
    let c = client()?;
    let auth = format!("Key {key}");
    let _ = app.emit("ai-prog", json!({ "phase": "queue", "text": "Küldés a felhőbe…" }));
    let r = c.post(format!("https://queue.fal.run/{ep}")).header("Authorization", &auth).header("Content-Type", "application/json").body(body.to_string()).send().await.map_err(|e| format!("fal.ai: {e}"))?;
    let code = r.status().as_u16();
    let b = r.bytes().await.map_err(|e| e.to_string())?;
    let sub: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
    if !(200..300).contains(&code) {
        let msg = sub["detail"].as_str().map(|s| s.to_string()).or_else(|| sub["detail"].as_array().map(|a| a.iter().filter_map(|x| x["msg"].as_str()).collect::<Vec<_>>().join("; "))).unwrap_or_else(|| String::from_utf8_lossy(&b).chars().take(200).collect());
        return Err(match code {
            401 | 403 => "a fal.ai kulcs érvénytelen vagy nincs rajta egyenleg".into(),
            404 => format!("a fal.ai nem ismeri ezt a modellt: {ep}"),
            _ => format!("fal.ai hiba ({code}): {msg}"),
        });
    }
    let status_url = sub["status_url"].as_str().ok_or("fal.ai: hiányzó status_url")?.to_string();
    let resp_url = sub["response_url"].as_str().ok_or("fal.ai: hiányzó response_url")?.to_string();
    let cancel_url = sub["cancel_url"].as_str().unwrap_or("").to_string();
    let t0 = std::time::Instant::now();
    loop {
        if CANCEL.load(Ordering::SeqCst) {
            if !cancel_url.is_empty() {
                let _ = c.put(&cancel_url).header("Authorization", &auth).send().await;
            }
            return Err("megszakítva".into());
        }
        if t0.elapsed().as_secs() > 1800 {
            return Err("a felhő nem válaszolt 30 percen belül".into());
        }
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        let Ok(r) = c.get(&status_url).header("Authorization", &auth).send().await else { continue };
        let Ok(b) = r.bytes().await else { continue };
        let s: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
        match s["status"].as_str().unwrap_or("") {
            "IN_QUEUE" => {
                let _ = app.emit("ai-prog", json!({ "phase": "queue", "text": format!("Sorban áll ({}. hely)", s["queue_position"].as_u64().unwrap_or(0) + 1), "secs": t0.elapsed().as_secs() }));
            }
            "IN_PROGRESS" => {
                let _ = app.emit("ai-prog", json!({ "phase": "sample", "text": if video { "Videó készül a felhőben…" } else { "Kép készül a felhőben…" }, "secs": t0.elapsed().as_secs() }));
            }
            "COMPLETED" => {
                if let Some(e) = s.get("error").filter(|e| !e.is_null()) {
                    return Err(format!("fal.ai: {}", e.as_str().map(|x| x.to_string()).unwrap_or(e.to_string())));
                }
                break;
            }
            _ => {}
        }
    }
    let r = c.get(&resp_url).header("Authorization", &auth).send().await.map_err(|e| format!("fal.ai: {e}"))?;
    let code = r.status().as_u16();
    let b = r.bytes().await.map_err(|e| e.to_string())?;
    let res: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
    if !(200..300).contains(&code) {
        return Err(format!("fal.ai hiba ({code}): {}", res["detail"].as_str().unwrap_or("ismeretlen")));
    }
    let url = find_url(&res).ok_or("a válaszban nincs kép vagy videó")?;
    let _ = app.emit("ai-prog", json!({ "phase": "save", "text": "Letöltés…" }));
    std::fs::create_dir_all(out_dir()).map_err(|e| e.to_string())?;
    let slug: String = ep.rsplit('/').take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("-").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '.').collect();
    let bytes: Vec<u8>;
    let mut ext = if video { "mp4".to_string() } else { "png".to_string() };
    if let Some(d) = url.strip_prefix("data:") {
        return Err(format!("a felhő beágyazott választ adott ({}), ezt még nem kezelem", d.split(';').next().unwrap_or("")));
    } else {
        let r = c.get(&url).send().await.map_err(|e| format!("letöltés: {e}"))?;
        let ct = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        ext = match ct.as_str() {
            "image/jpeg" => "jpg".into(),
            "image/webp" => "webp".into(),
            "image/png" => "png".into(),
            "video/webm" => "webm".into(),
            "video/mp4" => "mp4".into(),
            _ => url.split('?').next().and_then(|u| u.rsplit('.').next()).filter(|e| e.len() <= 4 && e.chars().all(|c| c.is_ascii_alphanumeric())).map(|e| e.to_lowercase()).unwrap_or(ext),
        };
        bytes = r.bytes().await.map_err(|e| e.to_string())?.to_vec();
    }
    let file = out_dir().join(format!("{}-{slug}.{ext}", stamp()));
    std::fs::write(&file, &bytes).map_err(|e| e.to_string())?;
    let meta = json!({
        "file": file.file_name().unwrap().to_string_lossy(), "kind": if video { "video" } else { "image" }, "source": "cloud", "model": ep, "model_name": ep,
        "prompt": req.prompt, "style": req.style, "negative": req.negative, "seed": res["seed"].as_i64().unwrap_or(req.seed), "width": res["images"][0]["width"].as_u64().unwrap_or(req.width as u64),
        "height": res["images"][0]["height"].as_u64().unwrap_or(req.height as u64), "secs": t0.elapsed().as_secs(), "time": chrono::Local::now().timestamp(),
    });
    save_meta(&file, &meta)?;
    Ok(meta)
}

/* ---------- galéria ---------- */
fn safe_name(n: &str) -> Result<PathBuf, String> {
    if n.is_empty() || n.len() > 200 || n.starts_with('.') || !n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) {
        return Err("érvénytelen fájlnév".into());
    }
    Ok(out_dir().join(n))
}

#[tauri::command]
pub fn ai_gallery() -> Vec<Value> {
    let mut v: Vec<Value> = std::fs::read_dir(out_dir())
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
                .filter_map(|p| std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()))
                .filter(|m| m["file"].as_str().map(|f| out_dir().join(f).exists()).unwrap_or(false))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|m| -m["time"].as_i64().unwrap_or(0));
    v
}

#[tauri::command]
pub fn ai_delete(file: String) -> Result<(), String> {
    let p = safe_name(&file)?;
    let _ = std::fs::remove_file(p.with_extension(format!("{}.json", p.extension().unwrap_or_default().to_string_lossy())));
    std::fs::remove_file(p).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn ai_reveal(file: Option<String>) -> Result<(), String> {
    let _ = std::fs::create_dir_all(out_dir());
    match file {
        Some(f) if !f.is_empty() => {
            let p = safe_name(&f)?;
            #[cfg(windows)]
            {
                winutil::hidden(std::process::Command::new("explorer.exe").arg(format!("/select,{}", p.display()))).spawn().map(|_| ()).map_err(|e| e.to_string())
            }
            #[cfg(target_os = "macos")]
            {
                std::process::Command::new("open").arg("-R").arg(&p).spawn().map(|_| ()).map_err(|e| e.to_string())
            }
            #[cfg(not(any(windows, target_os = "macos")))]
            {
                winutil::open_path(&p.display().to_string())
            }
        }
        _ => winutil::open_path(&out_dir().display().to_string()),
    }
}

#[tauri::command]
pub fn ai_open(file: String) -> Result<(), String> {
    winutil::open_path(&safe_name(&file)?.display().to_string())
}

#[tauri::command]
pub async fn ai_pick_image(app: tauri::AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let d = app.dialog().file().set_title("Kiindulókép").add_filter("Képek", &["png", "jpg", "jpeg", "webp"]);
    tauri::async_runtime::spawn_blocking(move || d.blocking_pick_file()).await.ok().flatten().and_then(|p| p.into_path().ok()).map(|p| p.display().to_string())
}

/// a galéria egy elemét kiindulóképnek: a teljes útvonal
#[tauri::command]
pub fn ai_path(file: String) -> Result<String, String> {
    Ok(safe_name(&file)?.display().to_string())
}

/* ---------- gstudio:// – a képek és videók a felületnek (videóhoz Range támogatással) ---------- */
pub fn protocol(req: &tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let resp = |code: u16, ct: &str, body: Vec<u8>| tauri::http::Response::builder().status(code).header("Content-Type", ct).header("Access-Control-Allow-Origin", "*").body(body).unwrap();
    let raw = req.uri().path().trim_start_matches('/');
    let name = percent_encoding::percent_decode_str(raw).decode_utf8_lossy().to_string();
    let Ok(p) = safe_name(&name) else { return resp(400, "text/plain", b"bad".to_vec()) };
    let ct = match p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "webm" => "video/webm",
        "mp4" => "video/mp4",
        "avi" => "video/x-msvideo",
        _ => "application/octet-stream",
    };
    let Ok(mut f) = std::fs::File::open(&p) else { return resp(404, "text/plain", b"nincs".to_vec()) };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let range = req.headers().get("range").and_then(|v| v.to_str().ok()).and_then(|r| r.strip_prefix("bytes=")).and_then(|r| {
        let (a, b) = r.split_once('-')?;
        let a: u64 = a.parse().ok()?;
        let b: u64 = if b.is_empty() { (a + 4_000_000).min(len.saturating_sub(1)) } else { b.parse().ok()? };
        (a <= b && b < len).then_some((a, b))
    });
    if let Some((a, b)) = range {
        use std::io::Seek;
        let mut buf = vec![0u8; (b - a + 1) as usize];
        if f.seek(std::io::SeekFrom::Start(a)).is_err() || f.read_exact(&mut buf).is_err() {
            return resp(500, "text/plain", b"read".to_vec());
        }
        return tauri::http::Response::builder()
            .status(206)
            .header("Content-Type", ct)
            .header("Accept-Ranges", "bytes")
            .header("Content-Range", format!("bytes {a}-{b}/{len}"))
            .header("Access-Control-Allow-Origin", "*")
            .body(buf)
            .unwrap();
    }
    let mut buf = Vec::with_capacity(len as usize);
    let _ = f.read_to_end(&mut buf);
    tauri::http::Response::builder().status(200).header("Content-Type", ct).header("Accept-Ranges", "bytes").header("Access-Control-Allow-Origin", "*").body(buf).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bar() {
        assert_eq!(parse_bar("  |==========>      | 3/20 - 1.23s/it").map(|x| (x.0, x.1)), Some((3, 20)));
        assert_eq!(parse_bar("[INFO ] loading 3/20"), None);
    }
    #[test]
    fn pat() {
        assert!(matches("z_image_turbo-Q4_0.gguf", "q4_0|.gguf"));
        assert!(!matches("z_image_turbo-Q4_K.gguf", "q4_0|.gguf"));
        assert!(matches("wan2.1_t2v_1.3B_fp16.safetensors", "wan2.1_t2v_1.3B_fp16.safetensors"));
        assert!(!matches("wan_2.1_vae.safetensors", "ae.safetensors"));
    }
    #[test]
    fn lits() {
        let (r, l) = split_literals("boritókép rajzfilm stílusban, karácsonyi hangulatban, HÓ A HÁZON felirattal");
        assert_eq!(l, vec!["HÓ A HÁZON".to_string()]);
        assert_eq!(r, "boritókép rajzfilm stílusban, karácsonyi hangulatban, felirattal");
        let (_, l) = split_literals("egy tábla „Boldog Karácsonyt” szöveggel, 3D render");
        assert_eq!(l, vec!["Boldog Karácsonyt".to_string()]);
    }
    #[test]
    fn url() {
        let v = json!({ "images": [{ "url": "https://x/a.png", "width": 1 }], "seed": 3 });
        assert_eq!(find_url(&v).as_deref(), Some("https://x/a.png"));
        let v = json!({ "video": { "url": "https://x/a.mp4" } });
        assert_eq!(find_url(&v).as_deref(), Some("https://x/a.mp4"));
    }
}
