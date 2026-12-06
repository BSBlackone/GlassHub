// GlassStatus: a gép állapota élőben (CPU, memória, GPU, lemezek, hálózat, hőmérsékletek, folyamatok).
// Egy háttérszál mér másodpercenként, amíg valaki kéri (Status fül, FPS overlay, Lights hőmérséklet effekt);
// ha 15 mp-ig senki sem kéri, leáll.
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Sampler {
    snap: Mutex<Value>,
    last_want: AtomicU64,
    last_procs: AtomicU64,
    running: AtomicBool,
    ping_ms: AtomicU64,
    /// mérési kör sorszáma: a ping szál kilép, ha új kör indult (ne halmozódjanak a szálak)
    gen: AtomicU64,
}
fn s() -> &'static Sampler {
    static S: OnceLock<Sampler> = OnceLock::new();
    S.get_or_init(Sampler::default)
}
fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// a legutóbbi mérés; elindítja a mérést, ha még nem fut
pub fn snapshot(procs: bool) -> Value {
    let st = s();
    st.last_want.store(now_ms(), Ordering::Relaxed);
    if procs {
        st.last_procs.store(now_ms(), Ordering::Relaxed);
    }
    if !st.running.swap(true, Ordering::SeqCst) {
        std::thread::Builder::new().name("gh-status".into()).spawn(sampler_loop).ok();
    }
    st.snap.lock().unwrap().clone()
}

fn sampler_loop() {
    use sysinfo::{Components, Disks, Networks, ProcessRefreshKind, ProcessesToUpdate, System};
    let st = s();
    let mut sys = System::new();
    let mut disks = Disks::new_with_refreshed_list();
    let mut nets = Networks::new_with_refreshed_list();
    let mut comps = Components::new_with_refreshed_list();
    let mut gpu = gpu::Gpu::new();
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    // ping: kis TCP kapcsolódás az 1.1.1.1:443-ra 5 mp-enként, külön szálon
    let gen = st.gen.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        while s().running.load(Ordering::Relaxed) && s().gen.load(Ordering::Relaxed) == gen {
            let t = Instant::now();
            let ok = std::net::TcpStream::connect_timeout(&"1.1.1.1:443".parse().unwrap(), Duration::from_millis(1500)).is_ok();
            s().ping_ms.store(if ok { t.elapsed().as_millis().max(1) as u64 } else { 0 }, Ordering::Relaxed);
            std::thread::sleep(Duration::from_secs(5));
        }
    });
    let mut last = Instant::now();
    let mut tick: u64 = 0;
    loop {
        std::thread::sleep(Duration::from_millis(1000));
        if now_ms().saturating_sub(st.last_want.load(Ordering::Relaxed)) > 15_000 {
            break;
        }
        let dt = last.elapsed().as_secs_f64().max(0.2);
        last = Instant::now();
        sys.refresh_cpu_usage();
        if tick % 5 == 0 {
            sys.refresh_cpu_frequency();
        }
        sys.refresh_memory();
        nets.refresh(true);
        disks.refresh(tick % 10 == 0);
        if tick % 3 == 0 {
            comps.refresh(false);
        }
        let want_procs = now_ms().saturating_sub(st.last_procs.load(Ordering::Relaxed)) < 5_000;
        if want_procs && tick % 2 == 0 {
            sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_cpu().with_memory());
        }
        let gpus = gpu.sample(tick);
        let ncpu = sys.cpus().len().max(1) as f32;

        let temps: Vec<Value> = comps
            .list()
            .iter()
            .filter_map(|c| c.temperature().filter(|t| t.is_finite() && *t > 0.0 && *t < 150.0).map(|t| json!({ "label": c.label(), "temp": t, "max": c.max(), "crit": c.critical() })))
            .collect();
        // CPU hőmérséklet: a legjobban CPU-nak látszó érzékelő
        let cpu_temp = comps
            .list()
            .iter()
            .filter(|c| {
                let l = c.label().to_lowercase();
                l.contains("cpu") || l.contains("package") || l.contains("tctl") || l.contains("tdie") || l.contains("core") || l.contains("pmu tdie") || l.contains("thermal zone")
            })
            .filter_map(|c| c.temperature())
            .filter(|t| t.is_finite() && *t > 0.0 && *t < 150.0)
            .fold(None, |a: Option<f32>, t| Some(a.map_or(t, |a| a.max(t))));

        let (mut rx, mut tx) = (0u64, 0u64);
        let mut ifaces: Vec<Value> = Vec::new();
        for (name, d) in nets.list() {
            rx += d.received();
            tx += d.transmitted();
            if d.total_received() + d.total_transmitted() > 0 {
                let ip = d.ip_networks().iter().find(|n| n.addr.is_ipv4()).map(|n| n.addr.to_string()).unwrap_or_default();
                ifaces.push(json!({ "name": name, "rx": d.received() as f64 / dt, "tx": d.transmitted() as f64 / dt, "ip": ip, "total_rx": d.total_received(), "total_tx": d.total_transmitted() }));
            }
        }
        ifaces.sort_by(|a, b| (b["total_rx"].as_u64().unwrap_or(0)).cmp(&a["total_rx"].as_u64().unwrap_or(0)));

        let dl: Vec<Value> = disks
            .list()
            .iter()
            .filter(|d| d.total_space() > 0)
            .map(|d| {
                let u = d.usage();
                json!({
                    "name": d.name().to_string_lossy(), "mount": d.mount_point().display().to_string(), "fs": d.file_system().to_string_lossy(),
                    "total": d.total_space(), "avail": d.available_space(), "kind": format!("{:?}", d.kind()), "removable": d.is_removable(),
                    "read": u.read_bytes as f64 / dt, "write": u.written_bytes as f64 / dt,
                })
            })
            .collect();

        let mut procs: Vec<Value> = Vec::new();
        if want_procs {
            let mut v: Vec<_> = sys.processes().values().filter(|p| p.pid().as_u32() != 0).collect();
            v.sort_by(|a, b| b.cpu_usage().partial_cmp(&a.cpu_usage()).unwrap_or(std::cmp::Ordering::Equal));
            procs = v.iter().take(12).map(|p| json!({ "pid": p.pid().as_u32(), "name": p.name().to_string_lossy(), "cpu": p.cpu_usage() / ncpu, "mem": p.memory() })).collect();
        }

        let snap = json!({
            "t": now_ms(),
            "cpu": {
                "usage": sys.global_cpu_usage(),
                "cores": sys.cpus().iter().map(|c| c.cpu_usage()).collect::<Vec<_>>(),
                "freq": sys.cpus().iter().map(|c| c.frequency()).max().unwrap_or(0),
                "temp": cpu_temp,
            },
            "mem": { "total": sys.total_memory(), "used": sys.used_memory(), "swap_total": sys.total_swap(), "swap_used": sys.used_swap() },
            "gpus": gpus,
            "disks": dl,
            "net": { "rx": rx as f64 / dt, "tx": tx as f64 / dt, "ifaces": ifaces },
            "temps": temps,
            "procs": procs,
            "uptime": System::uptime(),
            "ping": st.ping_ms.load(Ordering::Relaxed),
        });
        *st.snap.lock().unwrap() = snap;
        tick += 1;
    }
    st.running.store(false, Ordering::SeqCst);
}

/* ---------- állandó adatok ---------- */
fn static_info() -> Value {
    use sysinfo::System;
    let mut sys = System::new();
    sys.refresh_cpu_all();
    sys.refresh_memory();
    let cpu = sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default();
    let (board, bios, model) = board_info();
    json!({
        "os": System::long_os_version().unwrap_or_default(),
        "kernel": System::kernel_version().unwrap_or_default(),
        "host": System::host_name().unwrap_or_default(),
        "cpu": cpu,
        "cores": System::physical_core_count(&sys).unwrap_or(0),
        "threads": sys.cpus().len(),
        "mem": sys.total_memory(),
        "board": board, "bios": bios, "model": model,
        "gpus": gpu::adapters(),
        "boot": System::boot_time(),
        "elevated": crate::winutil::is_elevated(),
        "platform": std::env::consts::OS,
    })
}

#[cfg(windows)]
fn board_info() -> (String, String, String) {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    let k = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS");
    let g = |n: &str| k.as_ref().ok().and_then(|k| k.get_value::<String, _>(n).ok()).unwrap_or_default().trim().to_string();
    (format!("{} {}", g("BaseBoardManufacturer"), g("BaseBoardProduct")).trim().to_string(), format!("{} {}", g("BIOSVersion"), g("BIOSReleaseDate")).trim().to_string(), format!("{} {}", g("SystemManufacturer"), g("SystemProductName")).trim().to_string())
}
#[cfg(target_os = "macos")]
fn board_info() -> (String, String, String) {
    let model = std::process::Command::new("sysctl").args(["-n", "hw.model"]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    ("Apple".into(), String::new(), model)
}
#[cfg(not(any(windows, target_os = "macos")))]
fn board_info() -> (String, String, String) {
    let r = |p: &str| std::fs::read_to_string(p).unwrap_or_default().trim().to_string();
    (format!("{} {}", r("/sys/class/dmi/id/board_vendor"), r("/sys/class/dmi/id/board_name")), r("/sys/class/dmi/id/bios_version"), r("/sys/class/dmi/id/product_name"))
}

/* ---------- parancsok ---------- */
#[tauri::command]
pub fn st_snapshot(procs: Option<bool>) -> Value {
    snapshot(procs.unwrap_or(false))
}
#[tauri::command]
pub async fn st_static() -> Value {
    tauri::async_runtime::spawn_blocking(static_info).await.unwrap_or(Value::Null)
}
#[tauri::command]
pub fn st_kill(pid: u32) -> Result<(), String> {
    use sysinfo::{Pid, ProcessesToUpdate, System};
    let mut sys = System::new();
    let p = Pid::from_u32(pid);
    sys.refresh_processes(ProcessesToUpdate::Some(&[p]), true);
    match sys.process(p) {
        Some(pr) if pr.kill() => Ok(()),
        Some(_) => Err("a folyamat nem állítható le (rendszergazdai jog kellhet)".into()),
        None => Err("a folyamat már nem fut".into()),
    }
}
#[tauri::command]
pub fn st_open_taskmgr() -> Result<(), String> {
    #[cfg(windows)]
    let r = crate::winutil::hidden(&mut std::process::Command::new("taskmgr.exe")).spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").args(["-a", "Activity Monitor"]).spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let r = std::process::Command::new("gnome-system-monitor").spawn();
    r.map(|_| ()).map_err(|e| e.to_string())
}

/* ================= GPU ================= */
#[cfg(windows)]
pub mod gpu {
    use serde_json::{json, Value};
    use std::collections::HashMap;
    use windows_sys::Win32::System::Performance::*;

    pub struct Adapter {
        pub name: String,
        pub vendor: u32,
        pub vram: u64,
        pub luid: (i32, u32),
    }
    pub fn list() -> Vec<Adapter> {
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
        let mut out = Vec::new();
        unsafe {
            let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
            let mut i = 0;
            while let Ok(a) = f.EnumAdapters1(i) {
                i += 1;
                let Ok(d) = a.GetDesc1() else { continue };
                if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || d.VendorId == 0x1414 {
                    continue; // Microsoft Basic Render Driver
                }
                let n = d.Description.iter().position(|&c| c == 0).unwrap_or(d.Description.len());
                let luid = (d.AdapterLuid.HighPart, d.AdapterLuid.LowPart);
                if out.iter().any(|x: &Adapter| x.luid == luid) {
                    continue;
                }
                out.push(Adapter { name: String::from_utf16_lossy(&d.Description[..n]).trim().to_string(), vendor: d.VendorId, vram: d.DedicatedVideoMemory as u64, luid });
            }
        }
        out
    }
    pub fn vendor_name(v: u32) -> &'static str {
        match v {
            0x10DE => "NVIDIA",
            0x1002 | 0x1022 => "AMD",
            0x8086 => "Intel",
            0x5143 => "Qualcomm",
            _ => "",
        }
    }
    pub fn adapters() -> Vec<Value> {
        list().iter().map(|a| json!({ "name": a.name, "vendor": vendor_name(a.vendor), "vram": a.vram })).collect()
    }

    /* --- NVIDIA NVML (hőmérséklet, ventilátor, fogyasztás, órajel) --- */
    type NvInit = unsafe extern "C" fn() -> i32;
    type NvCount = unsafe extern "C" fn(*mut u32) -> i32;
    type NvHandle = unsafe extern "C" fn(u32, *mut *mut std::ffi::c_void) -> i32;
    type NvName = unsafe extern "C" fn(*mut std::ffi::c_void, *mut u8, u32) -> i32;
    type NvTemp = unsafe extern "C" fn(*mut std::ffi::c_void, u32, *mut u32) -> i32;
    type NvU32 = unsafe extern "C" fn(*mut std::ffi::c_void, *mut u32) -> i32;
    type NvClock = unsafe extern "C" fn(*mut std::ffi::c_void, u32, *mut u32) -> i32;
    #[repr(C)]
    struct NvUtil {
        gpu: u32,
        mem: u32,
    }
    #[repr(C)]
    struct NvMem {
        total: u64,
        free: u64,
        used: u64,
    }
    type NvUtilFn = unsafe extern "C" fn(*mut std::ffi::c_void, *mut NvUtil) -> i32;
    type NvMemFn = unsafe extern "C" fn(*mut std::ffi::c_void, *mut NvMem) -> i32;
    struct Nvml {
        devs: Vec<(String, *mut std::ffi::c_void)>,
        temp: NvTemp,
        util: NvUtilFn,
        mem: NvMemFn,
        power: Option<NvU32>,
        fan: Option<NvU32>,
        clock: Option<NvClock>,
        shutdown: Option<NvInit>,
    }
    unsafe impl Send for Nvml {}
    impl Drop for Nvml {
        fn drop(&mut self) {
            if let Some(f) = self.shutdown {
                unsafe {
                    f();
                }
            }
        }
    }
    fn nvml() -> Option<Nvml> {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        unsafe {
            let mut lib = std::ptr::null_mut();
            for p in ["nvml.dll", r"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll"] {
                let w: Vec<u16> = p.encode_utf16().chain(std::iter::once(0)).collect();
                lib = LoadLibraryW(w.as_ptr());
                if !lib.is_null() {
                    break;
                }
            }
            if lib.is_null() {
                return None;
            }
            let f = |n: &str| GetProcAddress(lib, format!("{n}\0").as_ptr());
            let init: NvInit = std::mem::transmute(f("nvmlInit_v2")?);
            let count: NvCount = std::mem::transmute(f("nvmlDeviceGetCount_v2")?);
            let handle: NvHandle = std::mem::transmute(f("nvmlDeviceGetHandleByIndex_v2")?);
            let name: NvName = std::mem::transmute(f("nvmlDeviceGetName")?);
            if init() != 0 {
                return None;
            }
            let mut n = 0u32;
            if count(&mut n) != 0 {
                return None;
            }
            let mut devs = Vec::new();
            for i in 0..n {
                let mut h = std::ptr::null_mut();
                if handle(i, &mut h) == 0 {
                    let mut buf = [0u8; 96];
                    name(h, buf.as_mut_ptr(), buf.len() as u32);
                    let l = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                    devs.push((String::from_utf8_lossy(&buf[..l]).to_string(), h));
                }
            }
            Some(Nvml {
                devs,
                temp: std::mem::transmute(f("nvmlDeviceGetTemperature")?),
                util: std::mem::transmute(f("nvmlDeviceGetUtilizationRates")?),
                mem: std::mem::transmute(f("nvmlDeviceGetMemoryInfo")?),
                power: f("nvmlDeviceGetPowerUsage").map(|p| std::mem::transmute(p)),
                fan: f("nvmlDeviceGetFanSpeed").map(|p| std::mem::transmute(p)),
                clock: f("nvmlDeviceGetClockInfo").map(|p| std::mem::transmute(p)),
                shutdown: f("nvmlShutdown").map(|p| std::mem::transmute(p)),
            })
        }
    }

    /* --- PDH: GPU kihasználtság és memória gyártótól függetlenül (mint a Feladatkezelő) --- */
    struct Pdh {
        q: isize,
        eng: isize,
        mem: isize,
    }
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
    impl Pdh {
        fn new() -> Option<Pdh> {
            unsafe {
                let mut q = 0isize;
                if PdhOpenQueryW(std::ptr::null(), 0, &mut q) != 0 {
                    return None;
                }
                let (mut eng, mut mem) = (0isize, 0isize);
                PdhAddEnglishCounterW(q, wide(r"\GPU Engine(*)\Utilization Percentage").as_ptr(), 0, &mut eng);
                PdhAddEnglishCounterW(q, wide(r"\GPU Adapter Memory(*)\Dedicated Usage").as_ptr(), 0, &mut mem);
                PdhCollectQueryData(q);
                Some(Pdh { q, eng, mem })
            }
        }
    }
    impl Drop for Pdh {
        fn drop(&mut self) {
            unsafe {
                PdhCloseQuery(self.q);
            }
        }
    }
    impl Pdh {
        fn array(&self, c: isize, fmt: u32) -> Vec<(String, f64)> {
            let mut out = Vec::new();
            if c == 0 {
                return out;
            }
            unsafe {
                let (mut size, mut n) = (0u32, 0u32);
                let r = PdhGetFormattedCounterArrayW(c, fmt, &mut size, &mut n, std::ptr::null_mut());
                if r != PDH_MORE_DATA || size == 0 {
                    return out;
                }
                let mut buf = vec![0u8; size as usize + 64];
                let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
                if PdhGetFormattedCounterArrayW(c, fmt, &mut size, &mut n, items) != 0 {
                    return out;
                }
                for i in 0..n as usize {
                    let it = &*items.add(i);
                    if it.FmtValue.CStatus != 0 && it.FmtValue.CStatus != 1 {
                        continue;
                    }
                    let mut l = 0;
                    while *it.szName.add(l) != 0 {
                        l += 1;
                    }
                    let name = String::from_utf16_lossy(std::slice::from_raw_parts(it.szName, l));
                    let v = if fmt == PDH_FMT_LARGE { it.FmtValue.Anonymous.largeValue as f64 } else { it.FmtValue.Anonymous.doubleValue };
                    out.push((name, v));
                }
            }
            out
        }
        /// adapter luid → (kihasználtság %, foglalt VRAM)
        fn sample(&self) -> HashMap<String, (f64, u64)> {
            unsafe {
                PdhCollectQueryData(self.q);
            }
            let mut per: HashMap<String, HashMap<String, f64>> = HashMap::new();
            for (name, v) in self.array(self.eng, PDH_FMT_DOUBLE) {
                // pid_1234_luid_0x00000000_0x0000D1A3_phys_0_eng_3_engtype_3D
                let Some(l) = name.find("luid_") else { continue };
                let luid = name[l + 5..].split("_phys").next().unwrap_or("").to_lowercase();
                let et = name.rsplit("engtype_").next().unwrap_or("").to_string();
                *per.entry(luid).or_default().entry(et).or_default() += v;
            }
            let mut out: HashMap<String, (f64, u64)> = HashMap::new();
            for (luid, e) in per {
                let u = e.values().cloned().fold(0.0, f64::max).min(100.0);
                out.entry(luid).or_default().0 = u;
            }
            for (name, v) in self.array(self.mem, PDH_FMT_LARGE) {
                let Some(l) = name.find("luid_") else { continue };
                let luid = name[l + 5..].split("_phys").next().unwrap_or("").to_lowercase();
                out.entry(luid).or_default().1 += v.max(0.0) as u64;
            }
            out
        }
    }

    pub struct Gpu {
        adapters: Vec<Adapter>,
        pdh: Option<Pdh>,
        nv: Option<Nvml>,
        last: HashMap<String, (f64, u64)>,
    }
    impl Gpu {
        pub fn new() -> Gpu {
            Gpu { adapters: list(), pdh: Pdh::new(), nv: nvml(), last: HashMap::new() }
        }
        pub fn sample(&mut self, tick: u64) -> Vec<Value> {
            // a "GPU Engine" számláló folyamatonként és motoronként külön példány (sok száz is lehet):
            // a lekérdezése drága, ezért 2 mp-enként frissítjük (a PDH úgyis a két mérés közti átlagot adja)
            if tick % 2 == 0 || self.last.is_empty() {
                if let Some(p) = self.pdh.as_ref() {
                    self.last = p.sample();
                }
            }
            let p = &self.last;
            let mut out = Vec::new();
            for a in &self.adapters {
                let key = format!("0x{:08x}_0x{:08x}", a.luid.0 as u32, a.luid.1);
                let (usage, used) = p.get(&key).cloned().unwrap_or((0.0, 0));
                let mut g = json!({ "name": a.name, "vendor": vendor_name(a.vendor), "usage": usage, "vram_total": a.vram, "vram_used": used });
                if let Some(nv) = &self.nv {
                    let short = |s: &str| s.to_lowercase().replace("nvidia", "").replace("geforce", "").split_whitespace().collect::<Vec<_>>().join(" ");
                    if let Some((_, h)) = nv.devs.iter().find(|(n, _)| short(n) == short(&a.name)).or_else(|| if a.vendor == 0x10DE && nv.devs.len() == 1 { nv.devs.first() } else { None }) {
                        unsafe {
                            let mut t = 0u32;
                            if (nv.temp)(*h, 0, &mut t) == 0 {
                                g["temp"] = json!(t);
                            }
                            let mut u = NvUtil { gpu: 0, mem: 0 };
                            if (nv.util)(*h, &mut u) == 0 {
                                g["usage"] = json!(u.gpu.max(usage as u32));
                            }
                            let mut m = NvMem { total: 0, free: 0, used: 0 };
                            if (nv.mem)(*h, &mut m) == 0 && m.total > 0 {
                                g["vram_total"] = json!(m.total);
                                g["vram_used"] = json!(m.used);
                            }
                            let mut v = 0u32;
                            if let Some(f) = nv.power {
                                if f(*h, &mut v) == 0 {
                                    g["power"] = json!(v as f64 / 1000.0);
                                }
                            }
                            if let Some(f) = nv.fan {
                                if f(*h, &mut v) == 0 {
                                    g["fan"] = json!(v);
                                }
                            }
                            if let Some(f) = nv.clock {
                                if f(*h, 0, &mut v) == 0 {
                                    g["clock"] = json!(v);
                                }
                                if f(*h, 2, &mut v) == 0 {
                                    g["mem_clock"] = json!(v);
                                }
                            }
                        }
                    }
                }
                out.push(g);
            }
            out
        }
    }
}

#[cfg(target_os = "macos")]
pub mod gpu {
    use serde_json::{json, Value};
    /// az ioreg IOAccelerator bejegyzéseiből: név és "Device Utilization %"
    fn ioreg() -> Vec<(String, f64, u64)> {
        let Ok(o) = std::process::Command::new("ioreg").args(["-r", "-d", "1", "-w", "0", "-c", "IOAccelerator"]).output() else { return vec![] };
        let s = String::from_utf8_lossy(&o.stdout);
        let mut out = Vec::new();
        for block in s.split("+-o ").skip(1) {
            let name = block.split_whitespace().next().unwrap_or("GPU").to_string();
            let num = |k: &str| block.find(k).and_then(|i| block[i + k.len()..].trim_start_matches(['"', '=', ' ']).split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse::<f64>().ok()));
            let model = block.find("\"model\" = \"").map(|i| block[i + 11..].split('"').next().unwrap_or("").to_string()).unwrap_or(name);
            out.push((model, num("\"Device Utilization %\"").unwrap_or(0.0), num("\"In use system memory\"").unwrap_or(0.0) as u64));
        }
        out
    }
    pub fn adapters() -> Vec<Value> {
        ioreg().into_iter().map(|(n, _, _)| json!({ "name": n, "vendor": if n.contains("Apple") { "Apple" } else { "" }, "vram": 0 })).collect()
    }
    pub struct Gpu(u32, Vec<Value>);
    impl Gpu {
        pub fn new() -> Gpu {
            Gpu(0, vec![])
        }
        pub fn sample(&mut self, _tick: u64) -> Vec<Value> {
            // az ioreg futtatása nem ingyenes: 2 mp-enként
            self.0 += 1;
            if self.0 % 2 == 1 || self.1.is_empty() {
                self.1 = ioreg().into_iter().map(|(n, u, m)| json!({ "name": n, "vendor": "Apple", "usage": u, "vram_total": 0, "vram_used": m })).collect();
            }
            self.1.clone()
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub mod gpu {
    use serde_json::Value;
    pub fn adapters() -> Vec<Value> {
        vec![]
    }
    pub struct Gpu;
    impl Gpu {
        pub fn new() -> Gpu {
            Gpu
        }
        pub fn sample(&mut self, _tick: u64) -> Vec<Value> {
            vec![]
        }
    }
}
