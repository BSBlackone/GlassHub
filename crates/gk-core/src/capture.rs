//! A fő gép (vezérlő) bemenet-elfogásának platformfüggetlen logikája.
//! A Windows alacsony szintű hookjai (win/hook.rs) minden valódi egér/billentyű eseménynél
//! ezt hívják, és ez dönti el, hogy az esemény helyben marad, vagy elnyeljük és továbbküldjük.

use crate::geom;
use crate::proto::{Edge, Key, Rect};
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Instant;
use tokio::sync::mpsc::UnboundedSender;

pub const VK_SHIFT: u16 = 0x10;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_MENU: u16 = 0x12;
pub const VK_LCONTROL: u16 = 0xA2;
pub const VK_RCONTROL: u16 = 0xA3;
pub const VK_LMENU: u16 = 0xA4;
pub const VK_RMENU: u16 = 0xA5;
pub const VK_F12: u16 = 0x7B;

#[derive(Debug, Clone, PartialEq)]
pub enum CapEvent {
    /// a kurzor nekiment egy szélnek, ahol szomszéd gép van
    EdgeHit { edge: Edge, frac: f32 },
    Move { dx: i32, dy: i32 },
    Button { b: u8, down: bool },
    Wheel { dx: i32, dy: i32 },
    Key { key: Key, down: bool },
    /// Ctrl+Alt+F12: azonnal vissza a fő gépre
    ForceLocal,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Pass,
    Swallow,
    /// elnyelés + a kurzor "parkoltatása" (a fő gép képernyőjének közepére)
    SwallowPark(i32, i32),
}

#[derive(Clone, Debug)]
pub struct CapConfig {
    pub screens: Vec<Rect>,
    /// melyik szélen van csatlakozott szomszéd
    pub edges: [bool; 4],
    /// sarkok holt zónája (képpont)
    pub corner: i32,
    /// ennyi ideig kell a szélnek nyomni a kurzort a váltáshoz (ms, 0 = azonnal)
    pub delay_ms: u64,
    /// lenyomott egérgombbal (pl. húzás közben) ne váltson
    pub block_while_button: bool,
}
impl Default for CapConfig {
    fn default() -> Self {
        CapConfig { screens: vec![], edges: [false; 4], corner: 10, delay_ms: 0, block_while_button: true }
    }
}

fn edge_idx(e: Edge) -> usize {
    match e {
        Edge::Left => 0,
        Edge::Right => 1,
        Edge::Top => 2,
        Edge::Bottom => 3,
    }
}

struct St {
    cfg: CapConfig,
    remote: bool,
    park: (i32, i32),
    last: Option<(i32, i32)>,
    contact: Option<(Edge, Instant)>,
    local_buttons: u8,
    local_keys: HashSet<u16>,
    ctrl: bool,
    alt: bool,
}

pub struct Capture {
    st: Mutex<St>,
    tx: UnboundedSender<CapEvent>,
}

impl Capture {
    pub fn new(tx: UnboundedSender<CapEvent>) -> Capture {
        Capture {
            st: Mutex::new(St {
                cfg: CapConfig::default(),
                remote: false,
                park: (0, 0),
                last: None,
                contact: None,
                local_buttons: 0,
                local_keys: HashSet::new(),
                ctrl: false,
                alt: false,
            }),
            tx,
        }
    }

    pub fn set_config(&self, cfg: CapConfig) {
        let mut s = self.st.lock().unwrap();
        if let Some(p) = cfg.screens.first() {
            s.park = (p.x + p.w / 2, p.y + p.h / 2);
        }
        s.cfg = cfg;
    }

    pub fn is_remote(&self) -> bool {
        self.st.lock().unwrap().remote
    }

    /// vissza helyi módba (a kurzort a hívó helyezi el)
    pub fn set_local(&self) {
        let mut s = self.st.lock().unwrap();
        s.remote = false;
        s.last = None;
        s.contact = None;
    }

    pub fn park_point(&self) -> (i32, i32) {
        self.st.lock().unwrap().park
    }

    fn send(&self, ev: CapEvent) {
        let _ = self.tx.send(ev);
    }

    pub fn on_mouse_move(&self, x: i32, y: i32) -> Action {
        let mut s = self.st.lock().unwrap();
        if s.remote {
            let (dx, dy) = (x - s.park.0, y - s.park.1);
            if dx != 0 || dy != 0 {
                self.send(CapEvent::Move { dx, dy });
            }
            return Action::Swallow;
        }
        let last = s.last.replace((x, y));
        if s.cfg.block_while_button && s.local_buttons != 0 {
            s.contact = None;
            return Action::Pass;
        }
        match edge_hit(&s.cfg, x, y, last) {
            Some((edge, frac)) => {
                let now = Instant::now();
                let ok = if s.cfg.delay_ms == 0 {
                    true
                } else {
                    match s.contact {
                        Some((e, t)) if e == edge => now.duration_since(t).as_millis() as u64 >= s.cfg.delay_ms,
                        _ => {
                            s.contact = Some((edge, now));
                            false
                        }
                    }
                };
                if ok {
                    s.remote = true;
                    s.contact = None;
                    s.last = None;
                    self.send(CapEvent::EdgeHit { edge, frac });
                    return Action::SwallowPark(s.park.0, s.park.1);
                }
                Action::Pass
            }
            None => {
                s.contact = None;
                Action::Pass
            }
        }
    }

    pub fn on_button(&self, b: u8, down: bool) -> Action {
        let mut s = self.st.lock().unwrap();
        let bit = 1u8 << (b & 7);
        if s.remote {
            if !down && s.local_buttons & bit != 0 {
                s.local_buttons &= !bit;
                return Action::Pass;
            }
            self.send(CapEvent::Button { b, down });
            return Action::Swallow;
        }
        if down {
            s.local_buttons |= bit;
        } else {
            s.local_buttons &= !bit;
        }
        Action::Pass
    }

    pub fn on_wheel(&self, dx: i32, dy: i32) -> Action {
        let s = self.st.lock().unwrap();
        if s.remote {
            self.send(CapEvent::Wheel { dx, dy });
            return Action::Swallow;
        }
        Action::Pass
    }

    pub fn on_key(&self, key: Key, down: bool) -> Action {
        let mut s = self.st.lock().unwrap();
        match key.vk {
            VK_CONTROL | VK_LCONTROL | VK_RCONTROL => s.ctrl = down,
            VK_MENU | VK_LMENU | VK_RMENU => s.alt = down,
            _ => {}
        }
        // AltGr: a Windows egy "álbal-Ctrl"-t is generál (scan 0x21D) – azt nem küldjük tovább,
        // a vezérelt gép a saját AltGr-jéhez magától előállítja
        let fake_ctrl = key.scan & 0x200 != 0;
        if s.remote {
            if down && key.vk == VK_F12 && s.ctrl && s.alt {
                self.send(CapEvent::ForceLocal);
                return Action::Swallow;
            }
            if !down && s.local_keys.remove(&key.vk) {
                return Action::Pass;
            }
            if !fake_ctrl {
                self.send(CapEvent::Key { key: Key { scan: key.scan & 0xFF, ..key }, down });
            }
            return Action::Swallow;
        }
        if down {
            s.local_keys.insert(key.vk);
        } else {
            s.local_keys.remove(&key.vk);
        }
        Action::Pass
    }
}

/// Elérte-e a kurzor egy olyan szélt, ahol szomszéd van (és amerre nincs másik saját monitor)
fn edge_hit(cfg: &CapConfig, x: i32, y: i32, last: Option<(i32, i32)>) -> Option<(Edge, f32)> {
    let screens = &cfg.screens;
    if screens.is_empty() || !cfg.edges.iter().any(|e| *e) {
        return None;
    }
    let inside = screens.iter().find(|r| r.contains(x, y));
    let m = match inside {
        Some(m) => *m,
        None => {
            // a hook koordinátája lehet a képernyőn kívül is (még nincs levágva)
            let (lx, ly) = last.unwrap_or((x, y));
            *screens.iter().find(|r| r.contains(lx, ly)).or_else(|| geom::nearest(screens, x, y))?
        }
    };
    for edge in Edge::all() {
        if !cfg.edges[edge_idx(edge)] {
            continue;
        }
        let at = match edge {
            Edge::Left => x <= m.x,
            Edge::Right => x >= m.right() - 1,
            Edge::Top => y <= m.y,
            Edge::Bottom => y >= m.bottom() - 1,
        };
        if !at {
            continue;
        }
        // a szél felé mozog (vagy nekinyomja)
        if let Some((lx, ly)) = last {
            let toward = match edge {
                Edge::Left => x <= lx,
                Edge::Right => x >= lx,
                Edge::Top => y <= ly,
                Edge::Bottom => y >= ly,
            };
            if !toward {
                continue;
            }
        }
        // a szélen túl van másik saját monitor? akkor az nem az asztal széle
        let (cx, cy) = (x.clamp(m.x, m.right() - 1), y.clamp(m.y, m.bottom() - 1));
        let (dx, dy) = edge.delta();
        if geom::in_any(screens, cx + dx, cy + dy) {
            continue;
        }
        // sarkok holt zónája
        let c = cfg.corner.max(0);
        let in_corner = match edge {
            Edge::Left | Edge::Right => cy < m.y + c || cy >= m.bottom() - c,
            Edge::Top | Edge::Bottom => cx < m.x + c || cx >= m.right() - c,
        };
        if in_corner {
            continue;
        }
        return Some((edge, geom::frac_along(screens, edge, cx, cy)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::unbounded_channel;

    fn cap() -> (Capture, tokio::sync::mpsc::UnboundedReceiver<CapEvent>) {
        let (tx, rx) = unbounded_channel();
        let c = Capture::new(tx);
        c.set_config(CapConfig {
            screens: vec![Rect { x: 0, y: 0, w: 1920, h: 1080 }],
            edges: [false, true, false, false],
            ..Default::default()
        });
        (c, rx)
    }

    #[test]
    fn switch_and_forward() {
        let (c, mut rx) = cap();
        assert_eq!(c.on_mouse_move(1900, 500), Action::Pass);
        assert_eq!(c.on_mouse_move(1919, 500), Action::SwallowPark(960, 540));
        match rx.try_recv().unwrap() {
            CapEvent::EdgeHit { edge, frac } => {
                assert_eq!(edge, Edge::Right);
                assert!((frac - 500.0 / 1079.0).abs() < 0.001);
            }
            e => panic!("{e:?}"),
        }
        assert_eq!(c.on_mouse_move(965, 538), Action::Swallow);
        assert_eq!(rx.try_recv().unwrap(), CapEvent::Move { dx: 5, dy: -2 });
        // a bal szélen nincs szomszéd
        c.set_local();
        assert_eq!(c.on_mouse_move(0, 500), Action::Pass);
    }

    #[test]
    fn key_handling() {
        let (c, mut rx) = cap();
        let k = |vk, scan| Key { vk, scan, ext: false };
        // helyben lenyomott Shift, majd átváltás
        assert_eq!(c.on_key(k(0xA0, 0x2A), true), Action::Pass);
        c.on_mouse_move(1900, 500);
        c.on_mouse_move(1919, 500);
        let _ = rx.try_recv();
        // a Shift felengedése helyben marad
        assert_eq!(c.on_key(k(0xA0, 0x2A), false), Action::Pass);
        // új billentyű megy tovább
        assert_eq!(c.on_key(k(0x41, 0x1E), true), Action::Swallow);
        assert_eq!(rx.try_recv().unwrap(), CapEvent::Key { key: k(0x41, 0x1E), down: true });
        // AltGr álbal-Ctrl: elnyelve, nem továbbítva
        assert_eq!(c.on_key(k(0xA2, 0x21D), true), Action::Swallow);
        assert!(rx.try_recv().is_err());
        // Ctrl+Alt+F12
        c.on_key(k(0xA2, 0x1D), true);
        c.on_key(k(0xA4, 0x38), true);
        while rx.try_recv().is_ok() {}
        assert_eq!(c.on_key(k(VK_F12, 0x58), true), Action::Swallow);
        assert_eq!(rx.try_recv().unwrap(), CapEvent::ForceLocal);
    }

    #[test]
    fn corner_and_buttons() {
        let (c, mut rx) = cap();
        c.on_mouse_move(1900, 3);
        assert_eq!(c.on_mouse_move(1919, 3), Action::Pass); // sarok
        c.on_button(0, true);
        c.on_mouse_move(1900, 500);
        assert_eq!(c.on_mouse_move(1919, 500), Action::Pass); // húzás közben
        c.on_button(0, false);
        assert_eq!(c.on_mouse_move(1925, 500), Action::SwallowPark(960, 540)); // kívüli koordináta
        assert!(matches!(rx.try_recv().unwrap(), CapEvent::EdgeHit { .. }));
    }
}
