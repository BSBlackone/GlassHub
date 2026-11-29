//! Windows-specifikus részek
pub(crate) mod micout;

pub(crate) fn hr_msg(e: &windows::core::Error) -> String {
    format!("0x{:08X} {}", e.code().0 as u32, e.message())
}
