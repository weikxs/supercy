//! The Supercy tray app for Linux (X11).

use std::process::ExitCode;

fn main() -> ExitCode {
    supercy_linux::x11::run()
}
