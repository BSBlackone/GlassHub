//! Közös memória a virtuális kamera DLL felé (lásd shared/proto.rs).
#[path = "../../shared/proto.rs"]
pub mod proto;
use proto::*;
use std::sync::atomic::Ordering;

pub struct Writer {
    #[cfg(windows)]
    handle: windows::Win32::Foundation::HANDLE,
    ptr: *mut u8,
    #[cfg(not(windows))]
    _mem: Vec<u64>,
}
unsafe impl Send for Writer {}
unsafe impl Sync for Writer {}

#[cfg(windows)]
pub fn now_ms() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}
#[cfg(not(windows))]
pub fn now_ms() -> u64 {
    use std::sync::OnceLock;
    static T0: OnceLock<std::time::Instant> = OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1_000_000
}

impl Writer {
    #[cfg(windows)]
    pub fn open() -> Result<Writer, String> {
        use windows::core::{w, PCWSTR};
        use windows::Win32::Foundation::*;
        use windows::Win32::Security::Authorization::*;
        use windows::Win32::Security::*;
        use windows::Win32::System::Memory::*;
        unsafe {
            let mut sd = PSECURITY_DESCRIPTOR::default();
            let have_sd = ConvertStringSecurityDescriptorToSecurityDescriptorW(w!("D:(A;;GA;;;WD)(A;;GA;;;AC)S:(ML;;NW;;;LW)"), SDDL_REVISION_1, &mut sd, None).is_ok();
            let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: false.into() };
            let name: Vec<u16> = SHM_NAME.encode_utf16().chain(Some(0)).collect();
            let h = CreateFileMappingW(INVALID_HANDLE_VALUE, if have_sd { Some(&sa) } else { None }, PAGE_READWRITE, 0, SHM_SIZE as u32, PCWSTR(name.as_ptr()));
            if have_sd {
                let _ = LocalFree(Some(HLOCAL(sd.0)));
            }
            let h = h.map_err(|e| format!("közös memória: {e}"))?;
            let view = MapViewOfFile(h, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, SHM_SIZE);
            if view.Value.is_null() {
                let _ = CloseHandle(h);
                return Err("közös memória leképezése sikertelen".into());
            }
            let w = Writer { handle: h, ptr: view.Value as *mut u8 };
            w.init();
            Ok(w)
        }
    }
    #[cfg(not(windows))]
    pub fn open() -> Result<Writer, String> {
        let mut mem = vec![0u64; SHM_SIZE / 8 + 1];
        let ptr = mem.as_mut_ptr() as *mut u8;
        let w = Writer { ptr, _mem: mem };
        w.init();
        Ok(w)
    }

    fn init(&self) {
        let h = self.header();
        h.version.store(VERSION, Ordering::Release);
        h.width.store(MAX_W, Ordering::Release);
        h.height.store(MAX_H, Ordering::Release);
        h.state.store(STATE_IDLE, Ordering::Release);
        h.heartbeat.store(now_ms(), Ordering::Release);
        h.magic.store(MAGIC, Ordering::Release);
    }

    pub fn header(&self) -> &Header {
        unsafe { &*(self.ptr as *const Header) }
    }
    pub fn beat(&self) {
        self.header().heartbeat.store(now_ms(), Ordering::Release);
    }
    pub fn set_state(&self, s: u32) {
        self.header().state.store(s, Ordering::Release);
        self.beat();
    }
    /// használja-e éppen valamelyik program a kamerát
    pub fn in_use(&self) -> bool {
        let b = self.header().reader_beat.load(Ordering::Acquire);
        b != 0 && now_ms().saturating_sub(b) < 2500
    }

    /// egy NV12 képkocka (w×h, sor-lépés = w) közzététele
    pub fn write(&self, nv12: &[u8], w: usize, h: usize) {
        let size = w * h * 3 / 2;
        if size > SLOT_SIZE || nv12.len() < size || w > 0xFFFF || h > 0xFFFF {
            return;
        }
        let hd = self.header();
        let i = ((hd.latest.load(Ordering::Acquire) as usize) + 1) % SLOTS;
        let s0 = hd.seq[i].load(Ordering::Acquire);
        hd.seq[i].store(s0 | 1, Ordering::Release);
        std::sync::atomic::fence(Ordering::Release);
        unsafe {
            std::ptr::copy_nonoverlapping(nv12.as_ptr(), self.ptr.add(HEADER_SIZE + i * SLOT_SIZE), size);
        }
        hd.dims[i].store(((w as u32) << 16) | h as u32, Ordering::Release);
        hd.seq[i].store((s0 | 1) + 1, Ordering::Release);
        hd.latest.store(i as u32, Ordering::Release);
        hd.frame_no.fetch_add(1, Ordering::AcqRel);
        hd.state.store(STATE_LIVE, Ordering::Release);
        hd.heartbeat.store(now_ms(), Ordering::Release);
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let h = self.header();
        h.heartbeat.store(0, Ordering::Release);
        h.state.store(STATE_IDLE, Ordering::Release);
        #[cfg(windows)]
        unsafe {
            use windows::Win32::System::Memory::*;
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.ptr as *mut _ });
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}
