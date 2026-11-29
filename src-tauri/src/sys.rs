// Windows rendszerhívások: futó folyamatok listája és .exe fájlverzió
#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// (pid, teljes elérési út) párok
    pub fn processes() -> Vec<(u32, String)> {
        let mut out = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE || snap.is_null() {
                return out;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(snap, &mut e) != 0;
            while ok {
                let pid = e.th32ProcessID;
                let name_len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let name = String::from_utf16_lossy(&e.szExeFile[..name_len]);
                if pid != 0 && name.to_lowercase().ends_with(".exe") {
                    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                    if !h.is_null() {
                        let mut buf = [0u16; 1024];
                        let mut len = buf.len() as u32;
                        if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0 {
                            out.push((pid, String::from_utf16_lossy(&buf[..len as usize])));
                        }
                        CloseHandle(h);
                    }
                }
                ok = Process32NextW(snap, &mut e) != 0;
            }
            CloseHandle(snap);
        }
        out
    }

    /// a Tauri a tauri.conf.json verzióját írja a ProductVersion mezőbe
    pub fn file_version(path: &str) -> Option<String> {
        unsafe {
            let w = wide(path);
            let mut handle = 0u32;
            let size = GetFileVersionInfoSizeW(w.as_ptr(), &mut handle);
            if size == 0 {
                return None;
            }
            let mut buf = vec![0u8; size as usize];
            if GetFileVersionInfoW(w.as_ptr(), 0, size, buf.as_mut_ptr() as *mut c_void) == 0 {
                return None;
            }
            let mut p: *mut c_void = std::ptr::null_mut();
            let mut len = 0u32;
            let root = wide("\\");
            if VerQueryValueW(buf.as_ptr() as *const c_void, root.as_ptr(), &mut p, &mut len) == 0 || p.is_null() {
                return None;
            }
            let fi = &*(p as *const VS_FIXEDFILEINFO);
            if fi.dwSignature != 0xFEEF04BD {
                return None;
            }
            let (ms, ls) = (fi.dwProductVersionMS, fi.dwProductVersionLS);
            Some(format!("{}.{}.{}", ms >> 16, ms & 0xFFFF, ls >> 16))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn processes() -> Vec<(u32, String)> {
        Vec::new()
    }
    pub fn file_version(_path: &str) -> Option<String> {
        None
    }
}

pub use imp::*;
