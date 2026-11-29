//! GlassCam virtuális kamera – DirectShow forrásszűrő DLL.
//! Nem meghajtó (driver): egy közönséges COM DLL, amit a kamerát használó programok (Discord, Zoom,
//! OBS, Chrome/Edge, Teams…) töltenek be. A képet a GlassCam app közös memóriájából veszi.
//!
//! Regisztráció: regsvr32 GlassCam64.dll (minden felhasználónak, rendszergazda), vagy
//! regsvr32 /n /i:user GlassCam64.dll (csak a jelenlegi felhasználónak, rendszergazda nélkül).
#![allow(non_snake_case)]
#![cfg(windows)]

mod conv;
mod filter;
mod fmt;
mod placeholder;
mod shm;

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Media::DirectShow::*;
use windows::Win32::Media::MediaFoundation::{CLSID_FilterMapper2, CLSID_VideoInputDeviceCategory, MEDIATYPE_Video, PIN_CATEGORY_CAPTURE};
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::*;

pub const CLSID_GLASSCAM: GUID = GUID::from_u128(0x086ffd2c_8c00_4c73_8974_0851d64fb7e9);
pub const NAME: &str = "GlassCam";

static OBJECTS: AtomicUsize = AtomicUsize::new(0);
static LOCKS: AtomicUsize = AtomicUsize::new(0);
static MODULE: AtomicIsize = AtomicIsize::new(0);
pub fn inc_obj() {
    OBJECTS.fetch_add(1, Ordering::AcqRel);
}
pub fn dec_obj() {
    OBJECTS.fetch_sub(1, Ordering::AcqRel);
}

#[no_mangle]
extern "system" fn DllMain(hinst: HINSTANCE, reason: u32, _r: *mut c_void) -> BOOL {
    if reason == 1 {
        MODULE.store(hinst.0 as isize, Ordering::Release);
    }
    true.into()
}

#[implement(IClassFactory)]
struct Factory;
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, riid: *const GUID, ppv: *mut *mut c_void) -> Result<()> {
        if ppv.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *ppv = std::ptr::null_mut() };
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let f = filter::create();
        unsafe { f.query(riid, ppv).ok() }
    }
    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            LOCKS.fetch_add(1, Ordering::AcqRel);
        } else {
            LOCKS.fetch_sub(1, Ordering::AcqRel);
        }
        Ok(())
    }
}

#[no_mangle]
unsafe extern "system" fn DllGetClassObject(rclsid: *const GUID, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if ppv.is_null() || rclsid.is_null() {
        return E_POINTER;
    }
    *ppv = std::ptr::null_mut();
    if *rclsid != CLSID_GLASSCAM {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let cf: IClassFactory = Factory.into();
    cf.query(riid, ppv)
}

#[no_mangle]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    if OBJECTS.load(Ordering::Acquire) == 0 && LOCKS.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

fn module_path() -> Vec<u16> {
    let mut buf = vec![0u16; 1024];
    let n = unsafe { GetModuleFileNameW(Some(HMODULE(MODULE.load(Ordering::Acquire) as *mut c_void)), &mut buf) } as usize;
    buf.truncate(n);
    buf
}

fn clsid_str() -> String {
    format!("{{{:?}}}", CLSID_GLASSCAM)
}

fn reg_set(root: HKEY, sub: &str, name: Option<&str>, val: &[u16]) -> Result<()> {
    unsafe {
        let mut k = HKEY::default();
        let subw = HSTRING::from(sub);
        RegCreateKeyExW(root, &subw, None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut k, None).ok()?;
        let mut data: Vec<u16> = val.to_vec();
        data.push(0);
        let bytes = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
        let r = match name {
            Some(n) => RegSetValueExW(k, &HSTRING::from(n), None, REG_SZ, Some(bytes)),
            None => RegSetValueExW(k, PCWSTR::null(), None, REG_SZ, Some(bytes)),
        };
        let _ = RegCloseKey(k);
        r.ok()
    }
}

/// HKEY_CLASSES_ROOT átirányítása a felhasználói ágra (rendszergazda nélküli regisztráció)
struct UserOverride(HKEY);
impl UserOverride {
    fn new() -> Result<Self> {
        unsafe {
            let mut k = HKEY::default();
            RegCreateKeyExW(HKEY_CURRENT_USER, w!("Software\\Classes"), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_ALL_ACCESS, None, &mut k, None).ok()?;
            RegOverridePredefKey(HKEY_CLASSES_ROOT, Some(k)).ok()?;
            Ok(UserOverride(k))
        }
    }
}
impl Drop for UserOverride {
    fn drop(&mut self) {
        unsafe {
            let _ = RegOverridePredefKey(HKEY_CLASSES_ROOT, None);
            let _ = RegCloseKey(self.0);
        }
    }
}

fn register() -> Result<()> {
    let clsid = clsid_str();
    let name: Vec<u16> = NAME.encode_utf16().collect();
    reg_set(HKEY_CLASSES_ROOT, &format!("CLSID\\{clsid}"), None, &name)?;
    reg_set(HKEY_CLASSES_ROOT, &format!("CLSID\\{clsid}\\InprocServer32"), None, &module_path())?;
    reg_set(HKEY_CLASSES_ROOT, &format!("CLSID\\{clsid}\\InprocServer32"), Some("ThreadingModel"), &"Both".encode_utf16().collect::<Vec<_>>())?;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let fm: IFilterMapper2 = CoCreateInstance(&CLSID_FilterMapper2, None, CLSCTX_INPROC_SERVER)?;
        let types = [REGPINTYPES { clsMajorType: &MEDIATYPE_Video, clsMinorType: &GUID::zeroed() }];
        let pins = [REGFILTERPINS2 {
            dwFlags: REG_PINFLAG_B_OUTPUT.0 as u32,
            cInstances: 1,
            nMediaTypes: 1,
            lpMediaType: types.as_ptr(),
            nMediums: 0,
            lpMedium: std::ptr::null(),
            clsPinCategory: &PIN_CATEGORY_CAPTURE,
        }];
        let rf = REGFILTER2 { dwVersion: 2, dwMerit: MERIT_DO_NOT_USE.0 as u32, Anonymous: REGFILTER2_0 { Anonymous2: REGFILTER2_0_1 { cPins2: 1, rgPins2: pins.as_ptr() } } };
        let inst = HSTRING::from(clsid.as_str());
        fm.RegisterFilter(&CLSID_GLASSCAM, &HSTRING::from(NAME), None, &CLSID_VideoInputDeviceCategory, &inst, &rf)?;
    }
    Ok(())
}

fn unregister() -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Ok(fm) = CoCreateInstance::<_, IFilterMapper2>(&CLSID_FilterMapper2, None, CLSCTX_INPROC_SERVER) {
            let inst = HSTRING::from(clsid_str().as_str());
            let _ = fm.UnregisterFilter(&CLSID_VideoInputDeviceCategory, &inst, &CLSID_GLASSCAM);
        }
        let _ = RegDeleteTreeW(HKEY_CLASSES_ROOT, &HSTRING::from(format!("CLSID\\{}", clsid_str())));
    }
    Ok(())
}

#[no_mangle]
extern "system" fn DllRegisterServer() -> HRESULT {
    match register() {
        Ok(()) => S_OK,
        Err(e) => e.code(),
    }
}

#[no_mangle]
extern "system" fn DllUnregisterServer() -> HRESULT {
    match unregister() {
        Ok(()) => S_OK,
        Err(e) => e.code(),
    }
}

/// regsvr32 /n /i:user → csak a jelenlegi felhasználónak (HKCU), rendszergazda nélkül
#[no_mangle]
unsafe extern "system" fn DllInstall(install: BOOL, cmd: PCWSTR) -> HRESULT {
    let user = !cmd.is_null() && cmd.to_string().map(|s| s.eq_ignore_ascii_case("user")).unwrap_or(false);
    let _ov = if user {
        match UserOverride::new() {
            Ok(o) => Some(o),
            Err(e) => return e.code(),
        }
    } else {
        None
    };
    let r = if install.as_bool() { register() } else { unregister() };
    match r {
        Ok(()) => S_OK,
        Err(e) => e.code(),
    }
}
