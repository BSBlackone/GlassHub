//! Operációs rendszer réteg. Windowson a valódi megvalósítás (win/), máshol szimuláció a tesztekhez.

use crate::capture::Capture;
use crate::proto::{ClipKind, Key, Rect};
use std::sync::{Arc, Mutex};

pub trait Platform: Send + Sync + 'static {
    fn screens(&self) -> Vec<Rect>;
    fn cursor(&self) -> (i32, i32);
    /// a helyi kurzor áthelyezése (visszatéréskor)
    fn set_cursor(&self, x: i32, y: i32);
    /// vezérelt gépen: abszolút egérmozgás bemenetként
    fn inject_move(&self, x: i32, y: i32);
    fn inject_button(&self, b: u8, down: bool);
    fn inject_wheel(&self, dx: i32, dy: i32);
    fn inject_key(&self, key: Key, down: bool);
    /// a fő gép kurzorának elrejtése, amíg egy másik gépet vezérlünk
    fn hide_cursor(&self, hide: bool);
    /// hookok telepítése (külön szálon)
    fn start_capture(&self, cap: Arc<Capture>);
    fn clip_seq(&self) -> u64;
    fn clip_get(&self, text: bool, image: bool) -> Option<(ClipKind, Vec<u8>)>;
    /// beállítja a vágólapot, és visszaadja az új sorszámot
    fn clip_set(&self, kind: ClipKind, data: &[u8]) -> u64;
    /// platformfüggő kapcsoló (pl. macOS: "swap_ctrl_cmd")
    fn set_option(&self, _key: &str, _on: bool) {}
    /// macOS: megvan-e a "Kisegítő hozzáférés" engedély (máshol None)
    fn permission(&self) -> Option<bool> {
        None
    }
    fn hostname(&self) -> String {
        std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "GlassKey".into())
    }
}

#[cfg(windows)]
pub fn native() -> Arc<dyn Platform> {
    Arc::new(crate::win::WinPlatform::new())
}
#[cfg(target_os = "macos")]
pub fn native() -> Arc<dyn Platform> {
    Arc::new(crate::mac::MacPlatform::new())
}
#[cfg(not(any(windows, target_os = "macos")))]
pub fn native() -> Arc<dyn Platform> {
    Arc::new(SimPlatform::new(vec![Rect { x: 0, y: 0, w: 1920, h: 1080 }]))
}

/// Szimulált gép a tesztekhez: a "bevitt" eseményeket naplózza
#[derive(Debug, Clone, PartialEq)]
pub enum SimEv {
    Move(i32, i32),
    Button(u8, bool),
    Wheel(i32, i32),
    Key(Key, bool),
    SetCursor(i32, i32),
    Hide(bool),
}

pub struct SimPlatform {
    pub screens: Mutex<Vec<Rect>>,
    pub cur: Mutex<(i32, i32)>,
    pub log: Mutex<Vec<SimEv>>,
    pub clip: Mutex<(u64, Option<(ClipKind, Vec<u8>)>)>,
    pub cap: Mutex<Option<Arc<Capture>>>,
    pub name: Mutex<String>,
}
impl SimPlatform {
    pub fn new(screens: Vec<Rect>) -> SimPlatform {
        SimPlatform {
            screens: Mutex::new(screens),
            cur: Mutex::new((100, 100)),
            log: Mutex::new(vec![]),
            clip: Mutex::new((1, None)),
            cap: Mutex::new(None),
            name: Mutex::new(String::new()),
        }
    }
    pub fn take_log(&self) -> Vec<SimEv> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }
    /// valódi felhasználói egérmozgás szimulálása (a hook útján)
    pub fn user_move(&self, x: i32, y: i32) {
        let cap = self.cap.lock().unwrap().clone();
        let act = cap.map(|c| c.on_mouse_move(x, y)).unwrap_or(crate::capture::Action::Pass);
        match act {
            crate::capture::Action::Pass => *self.cur.lock().unwrap() = (x, y),
            crate::capture::Action::Swallow => {}
            crate::capture::Action::SwallowPark(px, py) => *self.cur.lock().unwrap() = (px, py),
        }
    }
    /// relatív mozdulat a jelenlegi kurzorhoz képest (mint egy valódi egér)
    pub fn user_delta(&self, dx: i32, dy: i32) {
        let (x, y) = *self.cur.lock().unwrap();
        self.user_move(x + dx, y + dy);
    }
    pub fn user_key(&self, key: Key, down: bool) -> bool {
        let cap = self.cap.lock().unwrap().clone();
        cap.map(|c| c.on_key(key, down) != crate::capture::Action::Pass).unwrap_or(false)
    }
    pub fn user_copy(&self, kind: ClipKind, data: &[u8]) {
        let mut c = self.clip.lock().unwrap();
        c.0 += 1;
        c.1 = Some((kind, data.to_vec()));
    }
}
impl Platform for SimPlatform {
    fn screens(&self) -> Vec<Rect> {
        self.screens.lock().unwrap().clone()
    }
    fn cursor(&self) -> (i32, i32) {
        *self.cur.lock().unwrap()
    }
    fn set_cursor(&self, x: i32, y: i32) {
        *self.cur.lock().unwrap() = (x, y);
        self.log.lock().unwrap().push(SimEv::SetCursor(x, y));
    }
    fn inject_move(&self, x: i32, y: i32) {
        *self.cur.lock().unwrap() = (x, y);
        self.log.lock().unwrap().push(SimEv::Move(x, y));
    }
    fn inject_button(&self, b: u8, down: bool) {
        self.log.lock().unwrap().push(SimEv::Button(b, down));
    }
    fn inject_wheel(&self, dx: i32, dy: i32) {
        self.log.lock().unwrap().push(SimEv::Wheel(dx, dy));
    }
    fn inject_key(&self, key: Key, down: bool) {
        self.log.lock().unwrap().push(SimEv::Key(key, down));
    }
    fn hide_cursor(&self, hide: bool) {
        self.log.lock().unwrap().push(SimEv::Hide(hide));
    }
    fn start_capture(&self, cap: Arc<Capture>) {
        *self.cap.lock().unwrap() = Some(cap);
    }
    fn clip_seq(&self) -> u64 {
        self.clip.lock().unwrap().0
    }
    fn clip_get(&self, text: bool, image: bool) -> Option<(ClipKind, Vec<u8>)> {
        let c = self.clip.lock().unwrap();
        match &c.1 {
            Some((ClipKind::Text, d)) if text => Some((ClipKind::Text, d.clone())),
            Some((ClipKind::Image, d)) if image => Some((ClipKind::Image, d.clone())),
            _ => None,
        }
    }
    fn clip_set(&self, kind: ClipKind, data: &[u8]) -> u64 {
        let mut c = self.clip.lock().unwrap();
        c.0 += 1;
        c.1 = Some((kind, data.to_vec()));
        c.0
    }
    fn hostname(&self) -> String {
        let n = self.name.lock().unwrap().clone();
        if n.is_empty() {
            "Szimulált gép".into()
        } else {
            n
        }
    }
}
