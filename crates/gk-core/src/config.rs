//! Tartós beállítások: %APPDATA%\GlassKey\config.json
//! (saját kulcspár, párosított gépek, elrendezés, beállítások)

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub name: String,
    pub signal_url: String,
    pub clip_text: bool,
    pub clip_image: bool,
    pub corner: i32,
    pub delay_ms: u64,
    pub block_while_button: bool,
    pub hide_cursor: bool,
    /// Mac ↔ PC: a PC Ctrl gombja a Mac Cmd gombja (és fordítva)
    pub swap_ctrl_cmd: bool,
    pub internet: bool,
    pub tcp_port: u16,
    pub disc_port: u16,
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            name: String::new(),
            signal_url: "wss://glassshare-signal.onrender.com".into(),
            clip_text: true,
            clip_image: true,
            corner: 10,
            delay_ms: 0,
            block_while_button: true,
            hide_cursor: true,
            swap_ctrl_cmd: true,
            internet: true,
            tcp_port: 47801,
            disc_port: 47800,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Device {
    pub name: String,
    /// nyilvános kulcs (hex)
    pub pubkey: String,
    /// utolsó ismert helyi hálózati cím (ip:port)
    pub addr: Option<String>,
    /// internetes (jelzőszerver) azonosító
    pub signal_id: Option<String>,
    /// hely az elrendezésben – ha van, ezt a gépet MI vezéreljük
    pub pos: Option<(i32, i32)>,
    /// ez a gép vezérelheti a miénket (jóváhagytuk)
    pub may_control_me: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Config {
    pub private_key: String,
    pub public_key: String,
    pub signal_id: Option<String>,
    pub self_pos: (i32, i32),
    pub devices: BTreeMap<String, Device>,
    pub settings: Settings,
    #[serde(skip)]
    pub dir: PathBuf,
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}
/// rövid, olvasható eszközazonosító a nyilvános kulcsból
pub fn device_id(pubkey: &[u8]) -> String {
    hex(&pubkey[..8.min(pubkey.len())])
}

pub fn dir() -> PathBuf {
    if let Ok(p) = std::env::var("GLASSKEY_HOME") {
        return PathBuf::from(p);
    }
    if cfg!(target_os = "macos") {
        if let Some(h) = std::env::var_os("HOME") {
            return PathBuf::from(h).join("Library/Application Support/GlassKey");
        }
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("GlassKey")
}

impl Config {
    pub fn load(d: Option<PathBuf>) -> Config {
        let d = d.unwrap_or_else(dir);
        let p = d.join("config.json");
        let mut c: Config = std::fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        c.dir = d;
        if c.private_key.is_empty() || unhex(&c.private_key).map(|k| k.len() != 32).unwrap_or(true) {
            let (sk, pk) = crate::session::generate_keypair();
            c.private_key = hex(&sk);
            c.public_key = hex(&pk);
            c.save();
        }
        c
    }
    pub fn save(&self) {
        let d = self.dir.clone();
        let _ = std::fs::create_dir_all(&d);
        let tmp = d.join("config.json.tmp");
        if let Ok(s) = serde_json::to_string_pretty(self) {
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, d.join("config.json"));
            }
        }
    }
    pub fn my_id(&self) -> String {
        device_id(&unhex(&self.public_key).unwrap_or_default())
    }
}
