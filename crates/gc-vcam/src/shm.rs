//! A közös memória olvasása (a GlassCam app írja). Ha az app nem fut, a várakozó képet adjuk.
#[path = "../../shared/proto.rs"]
pub mod proto;

use crate::conv::Scaler;
use crate::fmt::Fmt;
use crate::placeholder::{self, Kind};
use proto::*;
use std::sync::atomic::Ordering;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Memory::*;
use windows::Win32::System::SystemInformation::GetTickCount64;

pub struct Shm {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}
unsafe impl Send for Shm {}

impl Shm {
    /// megnyitja vagy létrehozza a leképezést (mindenki írhatja-olvashatja, alacsony integritásszintről is)
    pub fn open() -> Option<Shm> {
        unsafe {
            let mut sd = PSECURITY_DESCRIPTOR::default();
            let have_sd = ConvertStringSecurityDescriptorToSecurityDescriptorW(w!("D:(A;;GA;;;WD)(A;;GA;;;AC)S:(ML;;NW;;;LW)"), SDDL_REVISION_1, &mut sd, None).is_ok();
            let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: false.into() };
            let name: Vec<u16> = SHM_NAME.encode_utf16().chain(Some(0)).collect();
            let h = CreateFileMappingW(INVALID_HANDLE_VALUE, if have_sd { Some(&sa) } else { None }, PAGE_READWRITE, 0, SHM_SIZE as u32, windows::core::PCWSTR(name.as_ptr()));
            if have_sd {
                let _ = LocalFree(Some(HLOCAL(sd.0)));
            }
            let h = match h {
                Ok(h) => h,
                Err(_) => {
                    // ha nem hozhatjuk létre, legalább megnyitni próbáljuk
                    OpenFileMappingW((FILE_MAP_READ | FILE_MAP_WRITE).0, false, windows::core::PCWSTR(name.as_ptr())).ok()?
                }
            };
            let view = MapViewOfFile(h, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, SHM_SIZE);
            if view.Value.is_null() {
                let _ = CloseHandle(h);
                return None;
            }
            Some(Shm { handle: h, view })
        }
    }
    pub fn header(&self) -> &Header {
        unsafe { &*(self.view.Value as *const Header) }
    }
    fn slot(&self, i: usize) -> &[u8] {
        unsafe { std::slice::from_raw_parts((self.view.Value as *const u8).add(HEADER_SIZE + i * SLOT_SIZE), SLOT_SIZE) }
    }
}
impl Drop for Shm {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.handle);
        }
    }
}

pub fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}

/// mi látszik éppen
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    NoApp,
    Idle,
    Paused,
    Live(u64),
}

pub struct Reader {
    shm: Option<Shm>,
    last_try: u64,
}

impl Reader {
    pub fn new() -> Self {
        let mut r = Reader { shm: None, last_try: 0 };
        r.ensure();
        r
    }
    fn ensure(&mut self) {
        if self.shm.is_none() && now_ms().saturating_sub(self.last_try) > 1000 {
            self.last_try = now_ms();
            self.shm = Shm::open();
        }
    }
    pub fn status(&mut self) -> Status {
        self.ensure();
        let Some(s) = &self.shm else { return Status::NoApp };
        let h = s.header();
        if h.magic.load(Ordering::Acquire) != MAGIC || now_ms().saturating_sub(h.heartbeat.load(Ordering::Acquire)) > 3000 {
            return Status::NoApp;
        }
        match h.state.load(Ordering::Acquire) {
            STATE_LIVE => Status::Live(h.frame_no.load(Ordering::Acquire)),
            STATE_PAUSED => Status::Paused,
            _ => Status::Idle,
        }
    }
    pub fn beat(&self) {
        if let Some(s) = &self.shm {
            s.header().reader_beat.store(now_ms(), Ordering::Release);
        }
    }
    pub fn add_reader(&self, d: i32) {
        if let Some(s) = &self.shm {
            if d > 0 {
                s.header().readers.fetch_add(1, Ordering::AcqRel);
            } else {
                let _ = s.header().readers.fetch_update(Ordering::AcqRel, Ordering::Acquire, |v| Some(v.saturating_sub(1)));
            }
        }
    }

    /// a legfrissebb kép (vagy a várakozó kép) a kért formátumban
    pub fn fill(&mut self, sc: &mut Scaler, f: &Fmt, out: &mut [u8]) -> Status {
        let st = self.status();
        if let (Status::Live(_), Some(s)) = (st, &self.shm) {
            let h = s.header();
            for _ in 0..3 {
                let i = (h.latest.load(Ordering::Acquire) as usize) % SLOTS;
                let seq0 = h.seq[i].load(Ordering::Acquire);
                if seq0 & 1 == 1 {
                    continue;
                }
                let d = h.dims[i].load(Ordering::Acquire);
                let (w, hh) = ((d >> 16) as usize, (d & 0xFFFF) as usize);
                if w < 2 || hh < 2 || w * hh * 3 / 2 > SLOT_SIZE {
                    break;
                }
                sc.convert(&s.slot(i)[..w * hh * 3 / 2], w, hh, f, out);
                if h.seq[i].load(Ordering::Acquire) == seq0 {
                    return st;
                }
            }
        }
        let k = match st {
            Status::NoApp => Kind::NoApp,
            Status::Paused => Kind::Paused,
            _ => Kind::Waiting,
        };
        sc.convert(placeholder::get(k), placeholder::W, placeholder::H, f, out);
        st
    }
}
