//! GlassKey mag – egy billentyűzet és egér több számítógéphez (szoftveres KVM).
pub mod capture;
pub mod config;
pub mod dib;
pub mod engine;
pub mod geom;
pub mod keymap;
pub mod lan;
pub mod link;
pub mod platform;
pub mod proto;
pub mod rtc;
pub mod session;
pub mod signal;
#[cfg(windows)]
pub mod win;
#[cfg(target_os = "macos")]
pub mod mac;

pub use engine::{Cmd, Emit, Engine};
