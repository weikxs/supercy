//! The Supercy tray app for Windows.

// No console window behind the tray app.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    supercy_windows::win::run()
}

/// The Windows shell does nothing elsewhere; its logic is tested as a library on every platform.
#[cfg(not(windows))]
fn main() -> ExitCode {
    ExitCode::FAILURE
}
