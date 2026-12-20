//! The local network: which cards to use, listening, and announcing the pairing window.

pub mod announce;
pub mod interfaces;
pub mod listen;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub mod mdns;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub mod system;
