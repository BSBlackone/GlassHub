// OpenRGB SDK hálózati protokoll (kliens). Az OpenRGB több ezer RGB eszközt támogat (alaplapok,
// memóriák, videokártyák, billentyűzetek, egerek, fejhallgatók, ventilátorok, LED szalagok, hűtők,
// Philips Hue, Nanoleaf stb.); a GlassHub a helyi OpenRGB szerverhez kapcsolódva vezérli mindet.
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub const PORT: u16 = 6742;
const MAX_PROTO: u32 = 4;

const REQUEST_CONTROLLER_COUNT: u32 = 0;
const REQUEST_CONTROLLER_DATA: u32 = 1;
const REQUEST_PROTOCOL_VERSION: u32 = 40;
const SET_CLIENT_NAME: u32 = 50;
const DEVICE_LIST_UPDATED: u32 = 100;
const REQUEST_RESCAN_DEVICES: u32 = 140;
const REQUEST_PROFILE_LIST: u32 = 150;
const REQUEST_LOAD_PROFILE: u32 = 152;
const UPDATELEDS: u32 = 1050;
const SETCUSTOMMODE: u32 = 1100;
const UPDATEMODE: u32 = 1101;
const SAVEMODE: u32 = 1102;

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Mode {
    pub name: String,
    pub value: i32,
    pub flags: u32,
    pub speed_min: u32,
    pub speed_max: u32,
    pub bright_min: u32,
    pub bright_max: u32,
    pub colors_min: u32,
    pub colors_max: u32,
    pub speed: u32,
    pub bright: u32,
    pub direction: u32,
    pub color_mode: u32,
    pub colors: Vec<u32>,
}
// mód jelzők
pub const MODE_HAS_SPEED: u32 = 1 << 0;
pub const MODE_HAS_BRIGHTNESS: u32 = 1 << 4;
pub const COLOR_MODE_PER_LED: u32 = 1;
pub const COLOR_MODE_SPECIFIC: u32 = 2;
pub const COLOR_MODE_RANDOM: u32 = 3;

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Zone {
    pub name: String,
    pub kind: i32,
    pub leds: u32,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Device {
    pub idx: u32,
    pub kind: i32,
    pub name: String,
    pub vendor: String,
    pub desc: String,
    pub version: String,
    pub serial: String,
    pub location: String,
    pub active_mode: i32,
    pub modes: Vec<Mode>,
    pub zones: Vec<Zone>,
    pub leds: Vec<String>,
    pub colors: Vec<u32>,
}

impl Device {
    /// a "Direct" / "Custom" mód indexe (szoftveres vezérléshez)
    pub fn direct_mode(&self) -> Option<usize> {
        self.modes.iter().position(|m| m.name.eq_ignore_ascii_case("direct")).or_else(|| self.modes.iter().position(|m| m.name.eq_ignore_ascii_case("custom") || m.name.eq_ignore_ascii_case("static") && m.color_mode == COLOR_MODE_PER_LED))
    }
}

pub fn kind_name(k: i32) -> &'static str {
    match k {
        0 => "motherboard",
        1 => "dram",
        2 => "gpu",
        3 => "cooler",
        4 => "ledstrip",
        5 => "keyboard",
        6 => "mouse",
        7 => "mousemat",
        8 => "headset",
        9 => "headset_stand",
        10 => "gamepad",
        11 => "light",
        12 => "speaker",
        13 => "virtual",
        14 => "storage",
        15 => "case",
        16 => "microphone",
        17 => "accessory",
        18 => "keypad",
        _ => "unknown",
    }
}

/* ---------- bájt olvasó ---------- */
struct Rd<'a> {
    b: &'a [u8],
    p: usize,
}
impl Rd<'_> {
    fn u16(&mut self) -> Result<u16, String> {
        let v = self.b.get(self.p..self.p + 2).ok_or("rövid csomag")?;
        self.p += 2;
        Ok(u16::from_le_bytes([v[0], v[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let v = self.b.get(self.p..self.p + 4).ok_or("rövid csomag")?;
        self.p += 4;
        Ok(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }
    fn skip(&mut self, n: usize) -> Result<(), String> {
        if self.p + n > self.b.len() {
            return Err("rövid csomag".into());
        }
        self.p += n;
        Ok(())
    }
    fn str(&mut self) -> Result<String, String> {
        let n = self.u16()? as usize;
        let v = self.b.get(self.p..self.p + n).ok_or("rövid csomag")?;
        self.p += n;
        let end = v.iter().position(|&c| c == 0).unwrap_or(v.len());
        Ok(String::from_utf8_lossy(&v[..end]).to_string())
    }
}

fn parse_mode(r: &mut Rd, proto: u32) -> Result<Mode, String> {
    let mut m = Mode { name: r.str()?, value: r.i32()?, flags: r.u32()?, speed_min: r.u32()?, speed_max: r.u32()?, ..Default::default() };
    if proto >= 3 {
        m.bright_min = r.u32()?;
        m.bright_max = r.u32()?;
    }
    m.colors_min = r.u32()?;
    m.colors_max = r.u32()?;
    m.speed = r.u32()?;
    if proto >= 3 {
        m.bright = r.u32()?;
    }
    m.direction = r.u32()?;
    m.color_mode = r.u32()?;
    let n = r.u16()?;
    for _ in 0..n {
        m.colors.push(r.u32()?);
    }
    Ok(m)
}

pub fn parse_device(idx: u32, b: &[u8], proto: u32) -> Result<Device, String> {
    let mut r = Rd { b, p: 0 };
    let _size = r.u32()?;
    let mut d = Device { idx, kind: r.i32()?, name: r.str()?, ..Default::default() };
    if proto >= 1 {
        d.vendor = r.str()?;
    }
    d.desc = r.str()?;
    d.version = r.str()?;
    d.serial = r.str()?;
    d.location = r.str()?;
    let nm = r.u16()?;
    d.active_mode = r.i32()?;
    for _ in 0..nm {
        d.modes.push(parse_mode(&mut r, proto)?);
    }
    let nz = r.u16()?;
    for _ in 0..nz {
        let name = r.str()?;
        let kind = r.i32()?;
        let _min = r.u32()?;
        let _max = r.u32()?;
        let leds = r.u32()?;
        let ml = r.u16()? as usize;
        r.skip(ml)?;
        if proto >= 4 {
            let ns = r.u16()?;
            for _ in 0..ns {
                r.str()?;
                r.i32()?;
                r.u32()?;
                r.u32()?;
            }
        }
        d.zones.push(Zone { name, kind, leds });
    }
    let nl = r.u16()?;
    for _ in 0..nl {
        d.leds.push(r.str()?);
        r.u32()?;
    }
    let nc = r.u16()?;
    for _ in 0..nc {
        d.colors.push(r.u32()?);
    }
    Ok(d)
}

pub fn ser_mode(m: &Mode, proto: u32) -> Vec<u8> {
    let mut v = Vec::new();
    let s = |v: &mut Vec<u8>, t: &str| {
        v.extend_from_slice(&((t.len() + 1) as u16).to_le_bytes());
        v.extend_from_slice(t.as_bytes());
        v.push(0);
    };
    s(&mut v, &m.name);
    v.extend_from_slice(&m.value.to_le_bytes());
    for x in [m.flags, m.speed_min, m.speed_max] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    if proto >= 3 {
        v.extend_from_slice(&m.bright_min.to_le_bytes());
        v.extend_from_slice(&m.bright_max.to_le_bytes());
    }
    v.extend_from_slice(&m.colors_min.to_le_bytes());
    v.extend_from_slice(&m.colors_max.to_le_bytes());
    v.extend_from_slice(&m.speed.to_le_bytes());
    if proto >= 3 {
        v.extend_from_slice(&m.bright.to_le_bytes());
    }
    v.extend_from_slice(&m.direction.to_le_bytes());
    v.extend_from_slice(&m.color_mode.to_le_bytes());
    v.extend_from_slice(&(m.colors.len() as u16).to_le_bytes());
    for c in &m.colors {
        v.extend_from_slice(&c.to_le_bytes());
    }
    v
}

/// (r, g, b) → OpenRGB szín (0x00BBGGRR)
pub fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

pub struct Client {
    s: TcpStream,
    pub proto: u32,
    /// a szerver saját protokollverziója (0.9: 4, 1.x: 5+)
    pub server_proto: u32,
    pub list_changed: bool,
}

impl Client {
    pub fn connect(host: &str, port: u16) -> Result<Client, String> {
        let addr = format!("{host}:{port}").parse().map_err(|e: std::net::AddrParseError| e.to_string())?;
        let s = TcpStream::connect_timeout(&addr, Duration::from_millis(800)).map_err(|e| e.to_string())?;
        s.set_nodelay(true).ok();
        s.set_read_timeout(Some(Duration::from_secs(5))).ok();
        s.set_write_timeout(Some(Duration::from_secs(3))).ok();
        let mut c = Client { s, proto: 0, server_proto: 0, list_changed: false };
        // protokoll verzió egyeztetés: a régi (0.5 előtti) szerverek nem válaszolnak erre
        c.send(0, REQUEST_PROTOCOL_VERSION, &MAX_PROTO.to_le_bytes())?;
        c.s.set_read_timeout(Some(Duration::from_millis(1500))).ok();
        let server = match c.recv(REQUEST_PROTOCOL_VERSION) {
            Ok(b) if b.len() >= 4 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            _ => 0,
        };
        c.server_proto = server;
        let proto = server.min(MAX_PROTO);
        c.s.set_read_timeout(Some(Duration::from_secs(5))).ok();
        c.proto = proto;
        c.send(0, SET_CLIENT_NAME, b"GlassHub\0")?;
        Ok(c)
    }
    fn send(&mut self, dev: u32, id: u32, data: &[u8]) -> Result<(), String> {
        let mut p = Vec::with_capacity(16 + data.len());
        p.extend_from_slice(b"ORGB");
        p.extend_from_slice(&dev.to_le_bytes());
        p.extend_from_slice(&id.to_le_bytes());
        p.extend_from_slice(&(data.len() as u32).to_le_bytes());
        p.extend_from_slice(data);
        self.s.write_all(&p).map_err(|e| e.to_string())
    }
    /// a várt válasz; közben jövő "eszközlista változott" jelzéseket feljegyzi
    fn recv(&mut self, want: u32) -> Result<Vec<u8>, String> {
        loop {
            let mut h = [0u8; 16];
            self.s.read_exact(&mut h).map_err(|e| e.to_string())?;
            if &h[0..4] != b"ORGB" {
                return Err("hibás OpenRGB csomag".into());
            }
            let id = u32::from_le_bytes([h[8], h[9], h[10], h[11]]);
            let len = u32::from_le_bytes([h[12], h[13], h[14], h[15]]) as usize;
            if len > 64 * 1024 * 1024 {
                return Err("túl nagy csomag".into());
            }
            let mut b = vec![0u8; len];
            self.s.read_exact(&mut b).map_err(|e| e.to_string())?;
            if id == DEVICE_LIST_UPDATED {
                self.list_changed = true;
                if want == DEVICE_LIST_UPDATED {
                    return Ok(b);
                }
                continue;
            }
            if id == want {
                return Ok(b);
            }
        }
    }
    /// jött-e közben "eszközlista változott" jelzés (nem blokkol)
    pub fn poll_changed(&mut self) -> bool {
        self.s.set_nonblocking(true).ok();
        let mut h = [0u8; 16];
        let got = matches!(self.s.peek(&mut h), Ok(n) if n >= 16);
        self.s.set_nonblocking(false).ok();
        if got {
            let _ = self.recv(DEVICE_LIST_UPDATED);
        }
        std::mem::take(&mut self.list_changed)
    }
    pub fn count(&mut self) -> Result<u32, String> {
        self.send(0, REQUEST_CONTROLLER_COUNT, &[])?;
        let b = self.recv(REQUEST_CONTROLLER_COUNT)?;
        Ok(u32::from_le_bytes(b.get(0..4).ok_or("rövid csomag")?.try_into().unwrap()))
    }
    pub fn device(&mut self, idx: u32) -> Result<Device, String> {
        if self.proto >= 1 {
            self.send(idx, REQUEST_CONTROLLER_DATA, &self.proto.to_le_bytes())?;
        } else {
            self.send(idx, REQUEST_CONTROLLER_DATA, &[])?;
        }
        let b = self.recv(REQUEST_CONTROLLER_DATA)?;
        parse_device(idx, &b, self.proto)
    }
    pub fn devices(&mut self) -> Result<Vec<Device>, String> {
        let n = self.count()?;
        let mut v = Vec::new();
        for i in 0..n {
            match self.device(i) {
                Ok(d) => v.push(d),
                Err(e) => log::warn!("OpenRGB eszköz {i}: {e}"),
            }
        }
        Ok(v)
    }
    /// az OpenRGB (1.0+) újrakeresi az eszközöket; a régebbiek figyelmen kívül hagyják
    pub fn rescan(&mut self) -> Result<(), String> {
        self.send(0, REQUEST_RESCAN_DEVICES, &[])
    }
    pub fn set_custom_mode(&mut self, dev: u32) -> Result<(), String> {
        self.send(dev, SETCUSTOMMODE, &[])
    }
    pub fn update_leds(&mut self, dev: u32, colors: &[u32]) -> Result<(), String> {
        let n = colors.len().min(u16::MAX as usize);
        let size = (4 + 2 + n * 4) as u32;
        let mut d = Vec::with_capacity(size as usize);
        d.extend_from_slice(&size.to_le_bytes());
        d.extend_from_slice(&(n as u16).to_le_bytes());
        for c in &colors[..n] {
            d.extend_from_slice(&c.to_le_bytes());
        }
        self.send(dev, UPDATELEDS, &d)
    }
    pub fn update_mode(&mut self, dev: u32, idx: i32, m: &Mode, save: bool) -> Result<(), String> {
        let md = ser_mode(m, self.proto);
        let size = (4 + 4 + md.len()) as u32;
        let mut d = Vec::new();
        d.extend_from_slice(&size.to_le_bytes());
        d.extend_from_slice(&idx.to_le_bytes());
        d.extend_from_slice(&md);
        self.send(dev, if save && self.proto >= 3 { SAVEMODE } else { UPDATEMODE }, &d)?;
        if save && self.proto >= 3 {
            // mentés után az aktív mód is legyen ez
            self.send(dev, UPDATEMODE, &d)?;
        }
        Ok(())
    }
    pub fn profiles(&mut self) -> Result<Vec<String>, String> {
        if self.proto < 2 {
            return Ok(vec![]);
        }
        self.send(0, REQUEST_PROFILE_LIST, &[])?;
        let b = self.recv(REQUEST_PROFILE_LIST)?;
        let mut r = Rd { b: &b, p: 0 };
        let _ = r.u32()?;
        let n = r.u16()?;
        let mut v = Vec::new();
        for _ in 0..n {
            v.push(r.str()?);
        }
        Ok(v)
    }
    pub fn load_profile(&mut self, name: &str) -> Result<(), String> {
        let mut d = name.as_bytes().to_vec();
        d.push(0);
        self.send(0, REQUEST_LOAD_PROFILE, &d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: &mut Vec<u8>, t: &str) {
        v.extend_from_slice(&((t.len() + 1) as u16).to_le_bytes());
        v.extend_from_slice(t.as_bytes());
        v.push(0);
    }
    #[test]
    fn device_roundtrip() {
        let m = Mode { name: "Direct".into(), value: 0, flags: 32, color_mode: 1, colors: vec![], ..Default::default() };
        let m2 = Mode { name: "Breathing".into(), value: 2, flags: 1 | 2, speed_min: 0, speed_max: 4, colors_min: 1, colors_max: 1, speed: 2, color_mode: 2, colors: vec![rgb(255, 0, 0)], ..Default::default() };
        let mut b = Vec::new();
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&5i32.to_le_bytes());
        for t in ["Teszt Billentyűzet", "Gyártó", "leírás", "1.0", "SN", "HID: /dev/x"] {
            s(&mut b, t);
        }
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&ser_mode(&m, 4));
        b.extend_from_slice(&ser_mode(&m2, 4));
        b.extend_from_slice(&1u16.to_le_bytes());
        s(&mut b, "Keys");
        b.extend_from_slice(&2i32.to_le_bytes());
        for x in [3u32, 3, 3] {
            b.extend_from_slice(&x.to_le_bytes());
        }
        // mátrix: 2 + 1*3 u32
        b.extend_from_slice(&(5u16 * 4).to_le_bytes());
        for x in [1u32, 3, 0, 1, 2] {
            b.extend_from_slice(&x.to_le_bytes());
        }
        b.extend_from_slice(&1u16.to_le_bytes()); // szegmens
        s(&mut b, "seg");
        b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(&3u16.to_le_bytes());
        for n in ["A", "B", "C"] {
            s(&mut b, n);
            b.extend_from_slice(&0u32.to_le_bytes());
        }
        b.extend_from_slice(&3u16.to_le_bytes());
        for _ in 0..3 {
            b.extend_from_slice(&rgb(1, 2, 3).to_le_bytes());
        }
        let d = parse_device(0, &b, 4).unwrap();
        assert_eq!(d.name, "Teszt Billentyűzet");
        assert_eq!(d.modes.len(), 2);
        assert_eq!(d.modes[1].colors, vec![0xff]);
        assert_eq!(d.zones[0].leds, 3);
        assert_eq!(d.leds.len(), 3);
        assert_eq!(d.colors[2], rgb(1, 2, 3));
        assert_eq!(d.direct_mode(), Some(0));
    }
}
