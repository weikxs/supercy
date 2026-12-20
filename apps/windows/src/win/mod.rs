//! Everything that calls Windows: the tray, the clipboard, the global shortcut, the history
//! window, pasting and the Credential Manager.
//!
//! This is the only module that may use `unsafe`, and only to call Win32 functions; each call
//! sits in a small function with a safe signature. Win32 takes and returns plain integers, so
//! integer conversions at that boundary are allowed here.
#![allow(unsafe_code)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

mod app;
mod capture;
mod clipboard;
mod consts;
mod dialogs;
mod editor;
mod keystore;
mod ocr;
mod pins;
mod popup;
mod startup;
mod sync;
mod system;
mod tray;

pub use app::run;
