//! A virtuális kamera DLL telepítése / regisztrálása.
//! A 64 és 32 bites DLL be van ágyazva az .exe-be. Alapból csak a jelenlegi felhasználónak regisztráljuk
//! (HKCU, rendszergazda nélkül, csendben). Kérésre minden felhasználónak / rendszergazdaként futó
//! programoknak is (HKLM, egyszeri UAC kérdés).
use serde_json::{json, Value};
use std::path::PathBuf;

static DLL64: &[u8] = include_bytes!(env!("GLASSCAM_VCAM64"));
static DLL32: &[u8] = include_bytes!(env!("GLASSCAM_VCAM32"));
pub const CLSID: &str = "{086FFD2C-8C00-4C73-8974-0851D64FB7E9}";

fn hash(b: &[u8]) -> String {
    // FNV-1a: a fájl tartalma szerinti mappa, így frissítéskor a régi (esetleg használatban lévő) DLL-t nem kell felülírni
    let mut h: u64 = 0xcbf29ce484222325;
    for x in b {
        h ^= *x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", h)
}

fn dir(machine: bool) -> PathBuf {
    let base = if machine { std::env::var_os("ProgramData") } else { std::env::var_os("LOCALAPPDATA") }
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("GlassCam").join("vcam").join(&hash(DLL64)[..12])
}

fn extract(machine: bool) -> Result<(PathBuf, PathBuf), String> {
    let d = dir(machine);
    std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    let p64 = d.join("GlassCam64.dll");
    let p32 = d.join("GlassCam32.dll");
    for (p, b) in [(&p64, DLL64), (&p32, DLL32)] {
        if std::fs::metadata(p).map(|m| m.len() as usize != b.len()).unwrap_or(true) {
            let tmp = p.with_extension("tmp");
            std::fs::write(&tmp, b).map_err(|e| format!("{}: {e}", p.display()))?;
            let _ = std::fs::remove_file(p);
            std::fs::rename(&tmp, p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
    }
    Ok((p64, p32))
}

#[cfg(windows)]
mod reg {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::*;
    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }
    /// a regisztrált InprocServer32 útvonal (ha van)
    pub fn inproc(root: HKEY, sub: &str) -> Option<String> {
        unsafe {
            let mut k: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(root, w(sub).as_ptr(), 0, KEY_READ, &mut k) != ERROR_SUCCESS {
                return None;
            }
            let mut buf = vec![0u16; 1024];
            let mut len = (buf.len() * 2) as u32;
            let mut typ = 0u32;
            let r = RegQueryValueExW(k, std::ptr::null(), std::ptr::null(), &mut typ, buf.as_mut_ptr() as *mut u8, &mut len);
            RegCloseKey(k);
            if r != ERROR_SUCCESS {
                return None;
            }
            let n = (len as usize / 2).min(buf.len());
            Some(String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string())
        }
    }
    pub fn user64() -> Option<String> {
        inproc(HKEY_CURRENT_USER, &format!("Software\\Classes\\CLSID\\{}\\InprocServer32", super::CLSID))
    }
    pub fn machine64() -> Option<String> {
        unsafe {
            let mut k: HKEY = std::ptr::null_mut();
            let sub = w(&format!("SOFTWARE\\Classes\\CLSID\\{}\\InprocServer32", super::CLSID));
            if RegOpenKeyExW(HKEY_LOCAL_MACHINE, sub.as_ptr(), 0, KEY_READ | KEY_WOW64_64KEY, &mut k) != ERROR_SUCCESS {
                return None;
            }
            RegCloseKey(k);
        }
        inproc(HKEY_LOCAL_MACHINE, &format!("SOFTWARE\\Classes\\CLSID\\{}\\InprocServer32", super::CLSID))
    }
}

#[cfg(windows)]
fn run_hidden(exe: &str, args: &[&str]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let st = std::process::Command::new(exe).args(args).creation_flags(0x0800_0000).status().map_err(|e| e.to_string())?;
    if st.success() {
        Ok(())
    } else {
        Err(format!("{exe} hibakód: {:?}", st.code()))
    }
}

/// regsvr32 rendszergazdaként (UAC kérdés), és megvárjuk
#[cfg(windows)]
fn run_elevated(exe: &str, args: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let w = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (verb, file, params) = (w("runas"), w(exe), w(args));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = 0;
        if ShellExecuteExW(&mut info) == 0 {
            return Err("a rendszergazdai engedélyt nem adtad meg".into());
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1u32;
        GetExitCodeProcess(info.hProcess, &mut code);
        windows_sys::Win32::Foundation::CloseHandle(info.hProcess);
        if code != 0 {
            return Err(format!("regsvr32 hibakód: {code}"));
        }
    }
    Ok(())
}

fn sysdir(sub: &str) -> String {
    let win = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    format!("{win}\\{sub}\\regsvr32.exe")
}

/// felhasználói regisztráció (csendes, rendszergazda nélkül), ha még nincs vagy régi
pub fn ensure_user() -> Result<bool, String> {
    #[cfg(windows)]
    {
        let (p64, p32) = extract(false)?;
        let want = p64.display().to_string();
        if reg::user64().map(|p| p.eq_ignore_ascii_case(&want)).unwrap_or(false) {
            return Ok(false);
        }
        let s64 = p64.display().to_string();
        let s32 = p32.display().to_string();
        run_hidden(&sysdir("System32"), &["/s", "/n", "/i:user", &s64])?;
        // 32 bites programoknak (ha van 32 bites Windows-alrendszer)
        let wow = sysdir("SysWOW64");
        if std::path::Path::new(&wow).exists() {
            if let Err(e) = run_hidden(&wow, &["/s", "/n", "/i:user", &s32]) {
                log::warn!("32 bites kamera regisztráció: {e}");
            }
        }
        log::info!("virtuális kamera regisztrálva (felhasználó): {s64}");
        Ok(true)
    }
    #[cfg(not(windows))]
    {
        let _ = extract;
        Ok(false)
    }
}

/// regisztráció minden felhasználónak (UAC)
pub fn install_machine() -> Result<(), String> {
    #[cfg(windows)]
    {
        let (p64, p32) = extract(true)?;
        run_elevated(&sysdir("System32"), &format!("/s \"{}\"", p64.display()))?;
        let wow = sysdir("SysWOW64");
        if std::path::Path::new(&wow).exists() {
            let _ = run_elevated(&wow, &format!("/s \"{}\"", p32.display()));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    Err("csak Windowson".into())
}

/// eltávolítás (felhasználói; a gépszintűhöz UAC)
pub fn uninstall() -> Result<(), String> {
    #[cfg(windows)]
    {
        if let Some(p) = reg::user64() {
            let _ = run_hidden(&sysdir("System32"), &["/s", "/u", "/n", "/i:user", &p]);
            let p32 = p.replace("GlassCam64.dll", "GlassCam32.dll");
            let wow = sysdir("SysWOW64");
            if std::path::Path::new(&wow).exists() {
                let _ = run_hidden(&wow, &["/s", "/u", "/n", "/i:user", &p32]);
            }
        }
        if let Some(p) = reg::machine64() {
            run_elevated(&sysdir("System32"), &format!("/s /u \"{p}\""))?;
            let wow = sysdir("SysWOW64");
            if std::path::Path::new(&wow).exists() {
                let _ = run_elevated(&wow, &format!("/s /u \"{}\"", p.replace("GlassCam64.dll", "GlassCam32.dll")));
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    Ok(())
}

pub fn status() -> Value {
    #[cfg(windows)]
    {
        let (u, m) = (reg::user64(), reg::machine64());
        json!({ "user": u.is_some(), "machine": m.is_some(), "path": m.or(u) })
    }
    #[cfg(not(windows))]
    json!({ "user": true, "machine": false, "path": null })
}
