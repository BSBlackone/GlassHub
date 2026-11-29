//! macOS réteg: Quartz eseménycsap (elfogás), CGEventPost (visszajátszás), monitorok,
//! NSPasteboard (vágólap), kurzor elrejtése. "Kisegítő hozzáférés" engedély kell hozzá.
#![allow(non_upper_case_globals, non_snake_case, clippy::missing_safety_doc)]

use crate::capture::{Action, Capture};
use crate::keymap;
use crate::platform::Platform;
use crate::proto::{ClipKind, Key, Rect};
use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

type Id = *mut c_void;
type CGEventRef = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct CGPoint {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

type TapCallback = extern "C" fn(proxy: *mut c_void, ty: u32, ev: CGEventRef, info: *mut c_void) -> CGEventRef;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(tap: u32, place: u32, options: u32, mask: u64, cb: TapCallback, info: *mut c_void) -> *mut c_void;
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
    fn CGEventGetLocation(e: CGEventRef) -> CGPoint;
    fn CGEventGetIntegerValueField(e: CGEventRef, field: u32) -> i64;
    fn CGEventSetIntegerValueField(e: CGEventRef, field: u32, v: i64);
    fn CGEventGetFlags(e: CGEventRef) -> u64;
    fn CGEventSetFlags(e: CGEventRef, f: u64);
    fn CGEventCreate(src: *const c_void) -> CGEventRef;
    fn CGEventCreateMouseEvent(src: *const c_void, ty: u32, p: CGPoint, button: u32) -> CGEventRef;
    fn CGEventCreateKeyboardEvent(src: *const c_void, keycode: u16, down: bool) -> CGEventRef;
    fn CGEventCreateScrollWheelEvent(src: *const c_void, units: u32, count: u32, w1: i32, ...) -> CGEventRef;
    fn CGEventPost(tap: u32, e: CGEventRef);
    fn CGEventSourceCreate(state: i32) -> *mut c_void;
    fn CGGetActiveDisplayList(max: u32, ids: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayBounds(id: u32) -> CGRect;
    fn CGMainDisplayID() -> u32;
    fn CGWarpMouseCursorPosition(p: CGPoint) -> i32;
    fn CGAssociateMouseAndMouseCursorPosition(connected: u32) -> i32;
    fn CGDisplayHideCursor(id: u32) -> i32;
    fn CGDisplayShowCursor(id: u32) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFMachPortCreateRunLoopSource(alloc: *const c_void, port: *mut c_void, order: isize) -> *mut c_void;
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopAddSource(rl: *mut c_void, src: *mut c_void, mode: *const c_void);
    fn CFRunLoopRun();
    fn CFRelease(o: *const c_void);
    fn CFStringCreateWithCString(alloc: *const c_void, s: *const c_char, enc: u32) -> *const c_void;
    fn CFDictionaryCreate(alloc: *const c_void, keys: *const *const c_void, vals: *const *const c_void, n: isize, kcb: *const c_void, vcb: *const c_void) -> *const c_void;
    static kCFRunLoopCommonModes: *const c_void;
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(opts: *const c_void) -> bool;
    static kAXTrustedCheckOptionPrompt: *const c_void;
}

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

#[link(name = "objc")]
extern "C" {
    fn objc_getClass(n: *const c_char) -> Id;
    fn sel_registerName(n: *const c_char) -> Id;
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(p: *mut c_void);
}

extern "C" {
    fn dlsym(h: *mut c_void, s: *const c_char) -> *mut c_void;
}

// eseménytípusok és mezők
const LDOWN: u32 = 1;
const LUP: u32 = 2;
const RDOWN: u32 = 3;
const RUP: u32 = 4;
const MOVED: u32 = 5;
const LDRAG: u32 = 6;
const RDRAG: u32 = 7;
const KEYDOWN: u32 = 10;
const KEYUP: u32 = 11;
const FLAGS: u32 = 12;
const SCROLL: u32 = 22;
const ODOWN: u32 = 25;
const OUP: u32 = 26;
const ODRAG: u32 = 27;
const TAP_OFF_TIMEOUT: u32 = 0xFFFF_FFFE;
const TAP_OFF_USER: u32 = 0xFFFF_FFFF;

const F_CLICKSTATE: u32 = 1;
const F_BUTTON: u32 = 3;
const F_DX: u32 = 4;
const F_DY: u32 = 5;
const F_KEYCODE: u32 = 9;
const F_SCROLL1: u32 = 11;
const F_SCROLL2: u32 = 12;
const F_SCROLL_CONT: u32 = 88;
const F_SCROLL_PT1: u32 = 96;
const F_SCROLL_PT2: u32 = 97;
const F_USERDATA: u32 = 42;
const MARK: i64 = 0x474B_5359; // a saját beinjektált eseményeink

const HID_TAP: u32 = 0;

static CAP: OnceLock<Arc<Capture>> = OnceLock::new();
static TAP: AtomicU64 = AtomicU64::new(0);
static SWAP: AtomicBool = AtomicBool::new(true);
static HIDDEN: AtomicBool = AtomicBool::new(false);

struct Inj {
    flags: u64,
    buttons: u8,
    pos: CGPoint,
    last_click: Option<(u8, Instant, CGPoint, i64)>,
    scroll_acc: (i32, i32),
}
static INJ: Mutex<Inj> = Mutex::new(Inj { flags: 0, buttons: 0, pos: CGPoint { x: 0.0, y: 0.0 }, last_click: None, scroll_acc: (0, 0) });

fn src() -> *const c_void {
    static S: OnceLock<usize> = OnceLock::new();
    *S.get_or_init(|| unsafe { CGEventSourceCreate(1) as usize }) as *const c_void
}

unsafe fn post(e: CGEventRef) {
    if e.is_null() {
        return;
    }
    CGEventSetIntegerValueField(e, F_USERDATA, MARK);
    CGEventPost(HID_TAP, e);
    CFRelease(e);
}

/* ---------------- objc segédek ---------------- */
unsafe fn cls(n: &str) -> Id {
    let c = CString::new(n).unwrap();
    objc_getClass(c.as_ptr())
}
unsafe fn sel(n: &str) -> Id {
    let c = CString::new(n).unwrap();
    sel_registerName(c.as_ptr())
}
unsafe fn msg0(o: Id, s: &str) -> Id {
    let f: extern "C" fn(Id, Id) -> Id = std::mem::transmute(objc_msgSend as *const ());
    f(o, sel(s))
}
unsafe fn msg1(o: Id, s: &str, a: Id) -> Id {
    let f: extern "C" fn(Id, Id, Id) -> Id = std::mem::transmute(objc_msgSend as *const ());
    f(o, sel(s), a)
}
unsafe fn msg2(o: Id, s: &str, a: Id, b: Id) -> Id {
    let f: extern "C" fn(Id, Id, Id, Id) -> Id = std::mem::transmute(objc_msgSend as *const ());
    f(o, sel(s), a, b)
}
unsafe fn nsstring(s: &str) -> Id {
    let c = CString::new(s.replace('\0', "")).unwrap();
    let f: extern "C" fn(Id, Id, *const c_char) -> Id = std::mem::transmute(objc_msgSend as *const ());
    f(cls("NSString"), sel("stringWithUTF8String:"), c.as_ptr())
}
unsafe fn nsdata_bytes(d: Id) -> Vec<u8> {
    if d.is_null() {
        return vec![];
    }
    let len: extern "C" fn(Id, Id) -> usize = std::mem::transmute(objc_msgSend as *const ());
    let n = len(d, sel("length"));
    let p = msg0(d, "bytes") as *const u8;
    if p.is_null() || n == 0 {
        return vec![];
    }
    std::slice::from_raw_parts(p, n).to_vec()
}
struct Pool(*mut c_void);
impl Pool {
    fn new() -> Pool {
        Pool(unsafe { objc_autoreleasePoolPush() })
    }
}
impl Drop for Pool {
    fn drop(&mut self) {
        unsafe { objc_autoreleasePoolPop(self.0) }
    }
}
const UTI_TEXT: &str = "public.utf8-plain-text";
const UTI_PNG: &str = "public.png";
const UTI_TIFF: &str = "public.tiff";

/* ---------------- eseménycsap (elfogás) ---------------- */

// módosító billentyűk: mac kód → eszközfüggő jelzőbit
fn mod_bit(kc: u16) -> Option<u64> {
    Some(match kc {
        0x38 => 0x02,   // bal Shift
        0x3C => 0x04,   // jobb Shift
        0x3B => 0x01,   // bal Control
        0x3E => 0x2000, // jobb Control
        0x3A => 0x20,   // bal Option
        0x3D => 0x40,   // jobb Option
        0x37 => 0x08,   // bal Cmd
        0x36 => 0x10,   // jobb Cmd
        _ => return None,
    })
}
// a módosító általános jelzőbitje
fn mod_generic(kc: u16) -> u64 {
    match kc {
        0x38 | 0x3C => 0x20000,
        0x3B | 0x3E => 0x40000,
        0x3A | 0x3D => 0x80000,
        0x37 | 0x36 => 0x100000,
        _ => 0,
    }
}

fn pc_key(kc: u16) -> Option<Key> {
    let (scan, ext, vk) = keymap::mac_to_pc(kc)?;
    let (scan, ext, vk) = if SWAP.load(Ordering::Relaxed) { keymap::swap_ctrl_win(scan, ext, vk) } else { (scan, ext, vk) };
    Some(Key { vk, scan, ext })
}

extern "C" fn tap_cb(_proxy: *mut c_void, ty: u32, ev: CGEventRef, _info: *mut c_void) -> CGEventRef {
    unsafe {
        if ty == TAP_OFF_TIMEOUT || ty == TAP_OFF_USER {
            let t = TAP.load(Ordering::Relaxed) as *mut c_void;
            if !t.is_null() {
                CGEventTapEnable(t, true);
            }
            return ev;
        }
        if CGEventGetIntegerValueField(ev, F_USERDATA) == MARK {
            return ev;
        }
        let Some(cap) = CAP.get() else { return ev };
        let act = match ty {
            MOVED | LDRAG | RDRAG | ODRAG => {
                if cap.is_remote() {
                    // a kurzor rögzítve van: a relatív elmozdulásból számolunk
                    let (px, py) = cap.park_point();
                    let dx = CGEventGetIntegerValueField(ev, F_DX) as i32;
                    let dy = CGEventGetIntegerValueField(ev, F_DY) as i32;
                    cap.on_mouse_move(px + dx, py + dy)
                } else {
                    let p = CGEventGetLocation(ev);
                    cap.on_mouse_move(p.x.round() as i32, p.y.round() as i32)
                }
            }
            LDOWN => cap.on_button(0, true),
            LUP => cap.on_button(0, false),
            RDOWN => cap.on_button(2, true),
            RUP => cap.on_button(2, false),
            ODOWN | OUP => {
                let b = match CGEventGetIntegerValueField(ev, F_BUTTON) {
                    2 => 1,
                    3 => 3,
                    4 => 4,
                    _ => return ev,
                };
                cap.on_button(b, ty == ODOWN)
            }
            SCROLL => {
                // Windows: 120 egység = egy kattanás (≈ 3 sor)
                let (dy, dx) = if CGEventGetIntegerValueField(ev, F_SCROLL_CONT) != 0 {
                    (CGEventGetIntegerValueField(ev, F_SCROLL_PT1) as i32 * 3, CGEventGetIntegerValueField(ev, F_SCROLL_PT2) as i32 * 3)
                } else {
                    (CGEventGetIntegerValueField(ev, F_SCROLL1) as i32 * 40, CGEventGetIntegerValueField(ev, F_SCROLL2) as i32 * 40)
                };
                if dx == 0 && dy == 0 {
                    Action::Pass
                } else {
                    cap.on_wheel(-dx, dy)
                }
            }
            KEYDOWN | KEYUP => {
                let kc = CGEventGetIntegerValueField(ev, F_KEYCODE) as u16;
                match pc_key(kc) {
                    Some(k) => cap.on_key(k, ty == KEYDOWN),
                    None => if cap.is_remote() { Action::Swallow } else { Action::Pass },
                }
            }
            FLAGS => {
                let kc = CGEventGetIntegerValueField(ev, F_KEYCODE) as u16;
                let flags = CGEventGetFlags(ev);
                if kc == 0x39 {
                    // Caps Lock: minden váltás egy teljes lenyomás
                    if let Some(k) = pc_key(kc) {
                        let a = cap.on_key(k, true);
                        cap.on_key(k, false);
                        a
                    } else {
                        Action::Pass
                    }
                } else if let (Some(bit), Some(k)) = (mod_bit(kc), pc_key(kc)) {
                    cap.on_key(k, flags & bit != 0)
                } else {
                    Action::Pass
                }
            }
            _ => Action::Pass,
        };
        match act {
            Action::Pass => ev,
            Action::Swallow => null_mut(),
            Action::SwallowPark(x, y) => {
                CGWarpMouseCursorPosition(CGPoint { x: x as f64, y: y as f64 });
                CGAssociateMouseAndMouseCursorPosition(0);
                null_mut()
            }
        }
    }
}

pub struct MacPlatform;

impl MacPlatform {
    pub fn new() -> MacPlatform {
        // engedélykérés (a rendszer párbeszédablakot mutat, ha még nincs megadva)
        unsafe {
            let keys = [kAXTrustedCheckOptionPrompt];
            let vals = [kCFBooleanTrue];
            let d = CFDictionaryCreate(null(), keys.as_ptr(), vals.as_ptr(), 1, &kCFTypeDictionaryKeyCallBacks as *const _ as _, &kCFTypeDictionaryValueCallBacks as *const _ as _);
            AXIsProcessTrustedWithOptions(d);
            if !d.is_null() {
                CFRelease(d);
            }
        }
        MacPlatform
    }
}
impl Default for MacPlatform {
    fn default() -> Self {
        Self::new()
    }
}

/// Engedélyezi, hogy a kurzor akkor is elrejthető legyen, ha nem a GlassKey az előtérben lévő app
unsafe fn allow_background_cursor() {
    let rtld_default = -2isize as *mut c_void;
    let conn = dlsym(rtld_default, c"_CGSDefaultConnection".as_ptr());
    let setp = dlsym(rtld_default, c"CGSSetConnectionProperty".as_ptr());
    if conn.is_null() || setp.is_null() {
        return;
    }
    let conn: extern "C" fn() -> i32 = std::mem::transmute(conn);
    let setp: extern "C" fn(i32, i32, *const c_void, *const c_void) -> i32 = std::mem::transmute(setp);
    let key = CFStringCreateWithCString(null(), c"SetsCursorInBackground".as_ptr(), 0x0800_0100);
    let c = conn();
    setp(c, c, key, kCFBooleanTrue);
    CFRelease(key);
}

impl Platform for MacPlatform {
    fn screens(&self) -> Vec<Rect> {
        let mut ids = [0u32; 16];
        let mut n = 0u32;
        let main = unsafe { CGMainDisplayID() };
        unsafe {
            CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n);
        }
        let mut v: Vec<(Rect, bool)> = ids[..n as usize]
            .iter()
            .map(|id| {
                let b = unsafe { CGDisplayBounds(*id) };
                (Rect { x: b.origin.x as i32, y: b.origin.y as i32, w: b.size.width as i32, h: b.size.height as i32 }, *id == main)
            })
            .collect();
        v.sort_by_key(|(_, m)| !*m);
        v.into_iter().map(|(r, _)| r).collect()
    }

    fn cursor(&self) -> (i32, i32) {
        unsafe {
            let e = CGEventCreate(null());
            if e.is_null() {
                return (0, 0);
            }
            let p = CGEventGetLocation(e);
            CFRelease(e);
            (p.x.round() as i32, p.y.round() as i32)
        }
    }

    fn set_cursor(&self, x: i32, y: i32) {
        unsafe {
            CGWarpMouseCursorPosition(CGPoint { x: x as f64, y: y as f64 });
            CGAssociateMouseAndMouseCursorPosition(1);
        }
    }

    fn inject_move(&self, x: i32, y: i32) {
        let mut s = INJ.lock().unwrap();
        let p = CGPoint { x: x as f64, y: y as f64 };
        let (ty, btn) = if s.buttons & 1 != 0 {
            (LDRAG, 0)
        } else if s.buttons & 4 != 0 {
            (RDRAG, 1)
        } else if s.buttons & 2 != 0 {
            (ODRAG, 2)
        } else {
            (MOVED, 0)
        };
        unsafe {
            let e = CGEventCreateMouseEvent(src(), ty, p, btn);
            if !e.is_null() {
                CGEventSetIntegerValueField(e, F_DX, (p.x - s.pos.x) as i64);
                CGEventSetIntegerValueField(e, F_DY, (p.y - s.pos.y) as i64);
                CGEventSetFlags(e, s.flags);
                post(e);
            }
        }
        s.pos = p;
    }

    fn inject_button(&self, b: u8, down: bool) {
        let mut s = INJ.lock().unwrap();
        let (ty, btn) = match b {
            0 => (if down { LDOWN } else { LUP }, 0),
            2 => (if down { RDOWN } else { RUP }, 1),
            1 => (if down { ODOWN } else { OUP }, 2),
            3 => (if down { ODOWN } else { OUP }, 3),
            4 => (if down { ODOWN } else { OUP }, 4),
            _ => return,
        };
        let bit = 1u8 << b;
        // dupla/tripla kattintás: a Mac a kattintásszámlálóból tudja
        let pos = s.pos;
        let clicks = if down {
            let n = match s.last_click {
                Some((lb, t, p, n)) if lb == b && t.elapsed().as_millis() < 500 && (p.x - pos.x).abs() < 5.0 && (p.y - pos.y).abs() < 5.0 => (n % 3) + 1,
                _ => 1,
            };
            s.last_click = Some((b, Instant::now(), pos, n));
            s.buttons |= bit;
            n
        } else {
            s.buttons &= !bit;
            s.last_click.map(|c| c.3).unwrap_or(1)
        };
        unsafe {
            let e = CGEventCreateMouseEvent(src(), ty, pos, btn);
            if !e.is_null() {
                CGEventSetIntegerValueField(e, F_CLICKSTATE, clicks);
                CGEventSetFlags(e, s.flags);
                post(e);
            }
        }
    }

    fn inject_wheel(&self, dx: i32, dy: i32) {
        let mut s = INJ.lock().unwrap();
        // 120 egység (egy kattanás) = 3 sor
        s.scroll_acc.0 += dy;
        s.scroll_acc.1 += dx;
        let ly = s.scroll_acc.0 / 40;
        let lx = s.scroll_acc.1 / 40;
        s.scroll_acc.0 -= ly * 40;
        s.scroll_acc.1 -= lx * 40;
        if lx == 0 && ly == 0 {
            return;
        }
        unsafe {
            let e = CGEventCreateScrollWheelEvent(src(), 1, 2, ly, -lx);
            post(e);
        }
    }

    fn inject_key(&self, key: Key, down: bool) {
        let (scan, ext, vk) = if SWAP.load(Ordering::Relaxed) { keymap::swap_ctrl_win(key.scan, key.ext, key.vk) } else { (key.scan, key.ext, key.vk) };
        let Some(kc) = keymap::pc_to_mac(scan, ext, vk) else { return };
        let mut s = INJ.lock().unwrap();
        if let Some(bit) = mod_bit(kc) {
            if down {
                s.flags |= bit | mod_generic(kc);
            } else {
                s.flags &= !bit;
                // az általános bit csak akkor törlődik, ha a pár sincs lenyomva
                let pair = match kc {
                    0x38 => 0x04,
                    0x3C => 0x02,
                    0x3B => 0x2000,
                    0x3E => 0x01,
                    0x3A => 0x40,
                    0x3D => 0x20,
                    0x37 => 0x10,
                    0x36 => 0x08,
                    _ => 0,
                };
                if s.flags & pair == 0 {
                    s.flags &= !mod_generic(kc);
                }
            }
        }
        unsafe {
            let e = CGEventCreateKeyboardEvent(src(), kc, down);
            if !e.is_null() {
                CGEventSetFlags(e, s.flags);
                post(e);
            }
        }
    }

    fn hide_cursor(&self, hide: bool) {
        unsafe {
            if hide {
                if !HIDDEN.swap(true, Ordering::SeqCst) {
                    allow_background_cursor();
                    CGDisplayHideCursor(CGMainDisplayID());
                }
            } else if HIDDEN.swap(false, Ordering::SeqCst) {
                CGDisplayShowCursor(CGMainDisplayID());
            }
        }
    }

    fn start_capture(&self, cap: Arc<Capture>) {
        if CAP.set(cap).is_err() {
            return;
        }
        std::thread::Builder::new()
            .name("gk-tap".into())
            .spawn(|| unsafe {
                let mask: u64 = [LDOWN, LUP, RDOWN, RUP, MOVED, LDRAG, RDRAG, KEYDOWN, KEYUP, FLAGS, SCROLL, ODOWN, OUP, ODRAG].iter().fold(0, |m, t| m | (1u64 << t));
                // engedély nélkül nem jön létre: addig újrapróbáljuk
                let tap = loop {
                    let t = CGEventTapCreate(HID_TAP, 0, 0, mask, tap_cb, null_mut());
                    if !t.is_null() {
                        break t;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(2));
                };
                TAP.store(tap as u64, Ordering::Relaxed);
                let src = CFMachPortCreateRunLoopSource(null(), tap, 0);
                CFRunLoopAddSource(CFRunLoopGetCurrent(), src, kCFRunLoopCommonModes);
                CGEventTapEnable(tap, true);
                log::info!("macOS eseménycsap aktív");
                CFRunLoopRun();
            })
            .ok();
    }

    fn clip_seq(&self) -> u64 {
        let _p = Pool::new();
        unsafe {
            let pb = msg0(cls("NSPasteboard"), "generalPasteboard");
            let f: extern "C" fn(Id, Id) -> isize = std::mem::transmute(objc_msgSend as *const ());
            f(pb, sel("changeCount")) as u64
        }
    }

    fn clip_get(&self, text: bool, image: bool) -> Option<(ClipKind, Vec<u8>)> {
        let _p = Pool::new();
        unsafe {
            let pb = msg0(cls("NSPasteboard"), "generalPasteboard");
            if text {
                let s = msg1(pb, "stringForType:", nsstring(UTI_TEXT));
                if !s.is_null() {
                    let p = msg0(s, "UTF8String") as *const c_char;
                    if !p.is_null() {
                        return Some((ClipKind::Text, CStr::from_ptr(p).to_bytes().to_vec()));
                    }
                }
            }
            if image {
                let d = msg1(pb, "dataForType:", nsstring(UTI_PNG));
                if !d.is_null() {
                    return Some((ClipKind::Image, nsdata_bytes(d)));
                }
                // képernyőkép / sok app csak TIFF-et tesz ki: PNG-vé alakítjuk
                let t = msg1(pb, "dataForType:", nsstring(UTI_TIFF));
                if !t.is_null() {
                    let rep = msg1(cls("NSBitmapImageRep"), "imageRepWithData:", t);
                    if !rep.is_null() {
                        let dict = msg0(cls("NSDictionary"), "dictionary");
                        let f: extern "C" fn(Id, Id, usize, Id) -> Id = std::mem::transmute(objc_msgSend as *const ());
                        let png = f(rep, sel("representationUsingType:properties:"), 4, dict);
                        if !png.is_null() {
                            return Some((ClipKind::Image, nsdata_bytes(png)));
                        }
                    }
                }
            }
            None
        }
    }

    fn clip_set(&self, kind: ClipKind, data: &[u8]) -> u64 {
        {
            let _p = Pool::new();
            unsafe {
                let pb = msg0(cls("NSPasteboard"), "generalPasteboard");
                msg0(pb, "clearContents");
                match kind {
                    ClipKind::Text => {
                        let s = nsstring(&String::from_utf8_lossy(data));
                        msg2(pb, "setString:forType:", s, nsstring(UTI_TEXT));
                    }
                    ClipKind::Image => {
                        let f: extern "C" fn(Id, Id, *const u8, usize) -> Id = std::mem::transmute(objc_msgSend as *const ());
                        let d = f(cls("NSData"), sel("dataWithBytes:length:"), data.as_ptr(), data.len());
                        msg2(pb, "setData:forType:", d, nsstring(UTI_PNG));
                    }
                }
            }
        }
        self.clip_seq()
    }

    fn hostname(&self) -> String {
        std::process::Command::new("scutil")
            .args(["--get", "ComputerName"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Mac".into())
    }

    fn set_option(&self, key: &str, on: bool) {
        if key == "swap_ctrl_cmd" {
            SWAP.store(on, Ordering::Relaxed);
        }
    }

    fn permission(&self) -> Option<bool> {
        Some(unsafe { AXIsProcessTrusted() })
    }
}
