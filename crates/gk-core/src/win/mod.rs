//! Windows réteg: alacsony szintű hookok (elfogás), SendInput (visszajátszás fizikai scan kódokkal),
//! monitorok, vágólap, a kurzor elrejtése.
#![allow(clippy::missing_safety_doc)]

use crate::capture::{Action, Capture};
use crate::platform::Platform;
use crate::proto::{ClipKind, Key, Rect};
use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CF_UNICODETEXT_: u32 = 13;
const CF_DIB_: u32 = 8;
const EXTRA_MARK: usize = 0x474B_5359; // "GKSY" – a saját beinjektált eseményeink jelölése

static CAP: OnceLock<Arc<Capture>> = OnceLock::new();
static HIDDEN: AtomicBool = AtomicBool::new(false);

pub struct WinPlatform;

impl WinPlatform {
    pub fn new() -> WinPlatform {
        unsafe {
            // fizikai képpontok mindenhol (hook, kurzor, monitorok, SendInput ugyanabban a rendszerben)
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            // ha egy korábbi futás összeomlott, a kurzor rejtve maradhatott: visszaállítjuk
            SystemParametersInfoW(SPI_SETCURSORS, 0, null_mut(), 0);
        }
        WinPlatform
    }
}

impl Default for WinPlatform {
    fn default() -> Self {
        Self::new()
    }
}

/* ---------------- hookok ---------------- */

unsafe extern "system" fn mouse_proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let ms = &*(l as *const MSLLHOOKSTRUCT);
        let injected = ms.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED) != 0;
        if !injected {
            if let Some(cap) = CAP.get() {
                let hi = (ms.mouseData >> 16) as u16;
                let act = match w as u32 {
                    WM_MOUSEMOVE => cap.on_mouse_move(ms.pt.x, ms.pt.y),
                    WM_LBUTTONDOWN => cap.on_button(0, true),
                    WM_LBUTTONUP => cap.on_button(0, false),
                    WM_MBUTTONDOWN => cap.on_button(1, true),
                    WM_MBUTTONUP => cap.on_button(1, false),
                    WM_RBUTTONDOWN => cap.on_button(2, true),
                    WM_RBUTTONUP => cap.on_button(2, false),
                    WM_XBUTTONDOWN => cap.on_button(if hi == 1 { 3 } else { 4 }, true),
                    WM_XBUTTONUP => cap.on_button(if hi == 1 { 3 } else { 4 }, false),
                    WM_MOUSEWHEEL => cap.on_wheel(0, hi as i16 as i32),
                    WM_MOUSEHWHEEL => cap.on_wheel(hi as i16 as i32, 0),
                    _ => Action::Pass,
                };
                match act {
                    Action::Pass => {}
                    Action::Swallow => return 1,
                    Action::SwallowPark(x, y) => {
                        SetCursorPos(x, y);
                        return 1;
                    }
                }
            }
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}

unsafe extern "system" fn kbd_proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(l as *const KBDLLHOOKSTRUCT);
        let injected = kb.flags & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED) != 0;
        if !injected {
            if let Some(cap) = CAP.get() {
                let down = matches!(w as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
                let key = Key { vk: kb.vkCode as u16, scan: kb.scanCode as u16, ext: kb.flags & LLKHF_EXTENDED != 0 };
                if cap.on_key(key, down) != Action::Pass {
                    return 1;
                }
            }
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}

/* ---------------- bevitel ---------------- */

fn send_inputs(inputs: &[INPUT]) {
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

fn mouse_input(dx: i32, dy: i32, data: i32, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as _, dwFlags: flags, time: 0, dwExtraInfo: EXTRA_MARK } },
    }
}

fn key_input(vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: EXTRA_MARK } },
    }
}

const VK_PAUSE_: u16 = 0x13;
const VK_NUMLOCK_: u16 = 0x90;
const VK_RSHIFT_: u16 = 0xA1;

/* ---------------- monitorok ---------------- */

unsafe extern "system" fn enum_mon(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    let v = &mut *(data as *mut Vec<(Rect, bool)>);
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(h, &mut mi) != 0 {
        let r = mi.rcMonitor;
        v.push((Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }, mi.dwFlags & MONITORINFOF_PRIMARY != 0));
    }
    1
}

/* ---------------- kurzor elrejtése ---------------- */

const OCR_IDS: [u32; 14] = [32512, 32513, 32514, 32515, 32516, 32642, 32643, 32644, 32645, 32646, 32648, 32649, 32650, 32651];

unsafe fn blank_cursor() -> HCURSOR {
    let and = [0xFFu8; 128];
    let xor = [0u8; 128];
    CreateCursor(GetModuleHandleW(null()), 0, 0, 32, 32, and.as_ptr() as _, xor.as_ptr() as _)
}

pub fn restore_cursors() {
    unsafe {
        SystemParametersInfoW(SPI_SETCURSORS, 0, null_mut(), 0);
    }
    HIDDEN.store(false, Ordering::SeqCst);
}

/* ---------------- vágólap ---------------- */

thread_local! {
    static CLIP_HWND: Cell<HWND> = const { Cell::new(null_mut()) };
}

fn clip_hwnd() -> HWND {
    CLIP_HWND.with(|c| {
        if c.get().is_null() {
            let cls: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let h = unsafe { CreateWindowExW(0, cls.as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), GetModuleHandleW(null()), null()) };
            c.set(h);
        }
        c.get()
    })
}

struct ClipGuard;
impl Drop for ClipGuard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}
fn open_clip() -> Option<ClipGuard> {
    let h = clip_hwnd();
    for _ in 0..20 {
        if unsafe { OpenClipboard(h) } != 0 {
            return Some(ClipGuard);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    None
}

impl Platform for WinPlatform {
    fn screens(&self) -> Vec<Rect> {
        let mut v: Vec<(Rect, bool)> = vec![];
        unsafe {
            EnumDisplayMonitors(null_mut(), null(), Some(enum_mon), &mut v as *mut _ as LPARAM);
        }
        // az elsődleges monitor kerül előre (oda parkol a kurzor)
        v.sort_by_key(|(_, p)| !*p);
        v.into_iter().map(|(r, _)| r).collect()
    }

    fn cursor(&self) -> (i32, i32) {
        let mut p = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut p);
        }
        (p.x, p.y)
    }

    fn set_cursor(&self, x: i32, y: i32) {
        unsafe {
            SetCursorPos(x, y);
        }
    }

    fn inject_move(&self, x: i32, y: i32) {
        let (vx, vy, vw, vh) = unsafe {
            (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1), GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1))
        };
        // a normalizált (0..65535) koordináta úgy, hogy pontosan erre a képpontra essen
        let nx = (((x - vx) as i64 * 65536 + vw as i64 - 1) / vw as i64) as i32;
        let ny = (((y - vy) as i64 * 65536 + vh as i64 - 1) / vh as i64) as i32;
        send_inputs(&[mouse_input(nx, ny, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)]);
    }

    fn inject_button(&self, b: u8, down: bool) {
        let (flags, data) = match (b, down) {
            (0, true) => (MOUSEEVENTF_LEFTDOWN, 0),
            (0, false) => (MOUSEEVENTF_LEFTUP, 0),
            (1, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
            (1, false) => (MOUSEEVENTF_MIDDLEUP, 0),
            (2, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
            (2, false) => (MOUSEEVENTF_RIGHTUP, 0),
            (3, d) => (if d { MOUSEEVENTF_XDOWN } else { MOUSEEVENTF_XUP }, 1),
            (4, d) => (if d { MOUSEEVENTF_XDOWN } else { MOUSEEVENTF_XUP }, 2),
            _ => return,
        };
        send_inputs(&[mouse_input(0, 0, data, flags)]);
    }

    fn inject_wheel(&self, dx: i32, dy: i32) {
        let mut v = vec![];
        if dy != 0 {
            v.push(mouse_input(0, 0, dy, MOUSEEVENTF_WHEEL));
        }
        if dx != 0 {
            v.push(mouse_input(0, 0, dx, MOUSEEVENTF_HWHEEL));
        }
        if !v.is_empty() {
            send_inputs(&v);
        }
    }

    fn inject_key(&self, key: Key, down: bool) {
        let up = if down { 0 } else { KEYEVENTF_KEYUP };
        // a Pause (és a scan kód nélküli gombok, pl. egyes médiagombok) virtuális kóddal mennek,
        // minden más fizikai scan kóddal – így a vezérelt gép saját kiosztása (pl. magyar) érvényesül
        if key.scan == 0 || key.vk == VK_PAUSE_ {
            let ext = if key.ext { KEYEVENTF_EXTENDEDKEY } else { 0 };
            send_inputs(&[key_input(key.vk, 0, up | ext)]);
            return;
        }
        // a hook a NumLockot és a jobb Shiftet "kiterjesztettként" jelzi, a valódi scan kódjuk viszont nem az
        let ext = key.ext && key.vk != VK_NUMLOCK_ && key.vk != VK_RSHIFT_;
        let flags = KEYEVENTF_SCANCODE | up | if ext { KEYEVENTF_EXTENDEDKEY } else { 0 };
        send_inputs(&[key_input(0, key.scan & 0xFF, flags)]);
    }

    fn hide_cursor(&self, hide: bool) {
        if hide {
            if HIDDEN.swap(true, Ordering::SeqCst) {
                return;
            }
            unsafe {
                for id in OCR_IDS {
                    let c = blank_cursor();
                    if !c.is_null() {
                        SetSystemCursor(c, id);
                    }
                }
            }
        } else if HIDDEN.load(Ordering::SeqCst) {
            restore_cursors();
        }
    }

    fn start_capture(&self, cap: Arc<Capture>) {
        if CAP.set(cap).is_err() {
            return;
        }
        std::thread::Builder::new()
            .name("gk-hook".into())
            .spawn(|| unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
                let hm = GetModuleHandleW(null());
                let mh = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hm, 0);
                let kh = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kbd_proc), hm, 0);
                if mh.is_null() || kh.is_null() {
                    log::warn!("a hookok telepítése sikertelen: {}", GetLastError());
                }
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .ok();
    }

    fn clip_seq(&self) -> u64 {
        unsafe { GetClipboardSequenceNumber() as u64 }
    }

    fn clip_get(&self, text: bool, image: bool) -> Option<(ClipKind, Vec<u8>)> {
        unsafe {
            let has_text = IsClipboardFormatAvailable(CF_UNICODETEXT_) != 0;
            let has_img = IsClipboardFormatAvailable(CF_DIB_) != 0;
            let want = if text && has_text {
                CF_UNICODETEXT_
            } else if image && has_img {
                CF_DIB_
            } else {
                return None;
            };
            let _g = open_clip()?;
            let h = GetClipboardData(want);
            if h.is_null() {
                return None;
            }
            let size = GlobalSize(h as _);
            let p = GlobalLock(h as _) as *const u8;
            if p.is_null() {
                return None;
            }
            let out = if want == CF_UNICODETEXT_ {
                let s = std::slice::from_raw_parts(p as *const u16, size / 2);
                let end = s.iter().position(|c| *c == 0).unwrap_or(s.len());
                Some((ClipKind::Text, String::from_utf16_lossy(&s[..end]).into_bytes()))
            } else {
                let dib = std::slice::from_raw_parts(p, size).to_vec();
                GlobalUnlock(h as _);
                drop(_g);
                // a hálózaton PNG megy (macOS-szel is működjön, és kisebb is)
                return crate::dib::dib_to_png(&dib).map(|png| (ClipKind::Image, png));
            };
            GlobalUnlock(h as _);
            out
        }
    }

    fn clip_set(&self, kind: ClipKind, data: &[u8]) -> u64 {
        unsafe {
            let (fmt, bytes): (u32, Vec<u8>) = match kind {
                ClipKind::Text => {
                    let s = String::from_utf8_lossy(data);
                    let w: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
                    (CF_UNICODETEXT_, w.iter().flat_map(|c| c.to_le_bytes()).collect())
                }
                ClipKind::Image => match crate::dib::png_to_dib(data) {
                    Some(d) => (CF_DIB_, d),
                    None => return GetClipboardSequenceNumber() as u64,
                },
            };
            if let Some(_g) = open_clip() {
                EmptyClipboard();
                let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
                if !h.is_null() {
                    let p = GlobalLock(h) as *mut u8;
                    if !p.is_null() {
                        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
                        GlobalUnlock(h);
                        if SetClipboardData(fmt, h as _).is_null() {
                            GlobalFree(h);
                        }
                    }
                }
            }
            GetClipboardSequenceNumber() as u64
        }
    }
}
