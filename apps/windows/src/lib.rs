//! Supercy for Windows: a tray app that records the clipboard into the shared Rust core and
//! pastes from a search window.
//!
//! The shell stays thin (docs/development/standards.md, section 7): the modules at the top are
//! plain Rust and tested on every platform; only `win` talks to Windows, and only it may use
//! `unsafe`, for system calls.

pub mod annotate;
pub mod capture;
pub mod demo;
pub mod files;
pub mod focus;
pub mod history;
pub mod html;
pub mod image;
pub mod input;
pub mod keystore;
pub mod ocr;
pub mod paste;
pub mod pin;
pub mod preferences;
pub mod repaint;
pub mod saving;
pub mod snapshot;
pub mod startup;
pub mod strings;
pub mod sync;
pub mod text;

#[cfg(windows)]
pub mod win;
