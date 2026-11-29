//! A gépek közötti üzenetek (titkosítás után, postcard bináris kódolással, kötegekben).

use serde::{Deserialize, Serialize};

pub const PROTO_VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
}

/// Képernyőszél
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}
impl Edge {
    pub fn opposite(self) -> Edge {
        match self {
            Edge::Left => Edge::Right,
            Edge::Right => Edge::Left,
            Edge::Top => Edge::Bottom,
            Edge::Bottom => Edge::Top,
        }
    }
    pub fn delta(self) -> (i32, i32) {
        match self {
            Edge::Left => (-1, 0),
            Edge::Right => (1, 0),
            Edge::Top => (0, -1),
            Edge::Bottom => (0, 1),
        }
    }
    pub fn all() -> [Edge; 4] {
        [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom]
    }
}

/// Billentyű: virtuális kód + fizikai scan kód (a kiosztástól független, pl. magyar billentyűzet)
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub vk: u16,
    pub scan: u16,
    pub ext: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipKind {
    Text,
    /// PNG (Windowson CF_DIB-ből/be alakítva, macOS-en public.png)
    Image,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Msg {
    Hello { name: String, version: String, proto: u32, screens: Vec<Rect>, controller: bool },
    /// a fogadó oldal döntése (jóváhagyás)
    Accept,
    Deny { reason: String },
    Screens(Vec<Rect>),
    /// vezérlő → vezérelt: a kurzor ezen a szélen, ennél az aránynál (0..1) érkezik
    Enter { edge: Edge, frac: f32 },
    /// vezérlő → vezérelt: a vezérlés elment innen (minden felengedése)
    Leave,
    /// vezérelt → vezérlő: a kurzor kiért ezen a szélen
    Exit { edge: Edge, frac: f32 },
    Move { dx: i32, dy: i32 },
    Button { b: u8, down: bool },
    Wheel { dx: i32, dy: i32 },
    Key { key: Key, down: bool },
    ReleaseAll,
    ClipStart { id: u32, kind: ClipKind, total: u32, hash: u64 },
    ClipData { id: u32, data: Vec<u8> },
    Ping { t: u64 },
    Pong { t: u64 },
    Bye,
}

impl Msg {
    pub fn is_bulk(&self) -> bool {
        matches!(self, Msg::ClipData { .. } | Msg::ClipStart { .. })
    }
}

pub fn encode_batch(msgs: &[Msg]) -> Vec<u8> {
    postcard::to_stdvec(msgs).unwrap_or_default()
}
pub fn decode_batch(b: &[u8]) -> Option<Vec<Msg>> {
    postcard::from_bytes(b).ok()
}

pub fn fnv64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}
