//! Supercy for Linux: a tray app that records the clipboard into the shared Rust core and pastes
//! from a search window. X11 only for now; on Wayland it says so and quits.
//!
//! The shell stays thin (docs/development/standards.md, section 7), as on Windows: the modules at
//! the top are plain Rust and tested on every platform, without GTK; only `x11` (the `gui`
//! feature) talks to the X server, GTK and D-Bus.

pub mod annotate;
pub mod autostart;
pub mod capture;
pub mod config;
pub mod dirs;
pub mod files;
pub mod history;
pub mod image;
pub mod input;
pub mod keystore;
pub mod paste;
pub mod pictures;
pub mod pin;
pub mod preferences;
pub mod saving;
pub mod screenshot;
pub mod session;
pub mod strings;
pub mod sync;
pub mod tray;

#[cfg(feature = "gui")]
pub mod x11;
