//! A GlassCam app (író) és a virtuális kamera DLL (olvasó) közös memória-formátuma.
//! Egy névvel ellátott fájlleképezés: fejléc + 3 képkocka-hely (NV12, BT.601 korlátozott tartomány).
//! Az író mindig a "legutóbbi" utáni helyre ír, a hely sorszáma írás közben páratlan (seqlock).
#![allow(dead_code)]
use std::sync::atomic::{AtomicU32, AtomicU64};

pub const SHM_NAME: &str = "Local\\GlassCam.Frame.v1";
pub const MAGIC: u32 = 0x4D41_4347; // "GCAM"
pub const VERSION: u32 = 1;
pub const MAX_W: u32 = 1920;
pub const MAX_H: u32 = 1080;
pub const SLOTS: usize = 3;
pub const HEADER_SIZE: usize = 4096;
pub const SLOT_SIZE: usize = (MAX_W * MAX_H * 3 / 2) as usize;
pub const SHM_SIZE: usize = HEADER_SIZE + SLOTS * SLOT_SIZE;

/// állapot: az app fut, de nincs telefon / élő kép / a telefon szünetel
pub const STATE_IDLE: u32 = 0;
pub const STATE_LIVE: u32 = 1;
pub const STATE_PAUSED: u32 = 2;

#[repr(C)]
pub struct Header {
    pub magic: AtomicU32,
    pub version: AtomicU32,
    pub width: AtomicU32,
    pub height: AtomicU32,
    pub state: AtomicU32,
    pub latest: AtomicU32,
    /// az író életjele (GetTickCount64 ms) – ha 3 mp-nél régebbi, az app nem fut
    pub heartbeat: AtomicU64,
    /// összes megírt képkocka
    pub frame_no: AtomicU64,
    /// helyenkénti sorszám (páratlan = írás folyamatban)
    pub seq: [AtomicU64; SLOTS],
    /// helyenként: képkocka mérete (szélesség << 16 | magasság)
    pub dims: [AtomicU32; SLOTS],
    /// hány program olvassa éppen a kamerát (DLL-ek számolják)
    pub readers: AtomicU32,
    /// az olvasók életjele (GetTickCount64 ms)
    pub reader_beat: AtomicU64,
}
