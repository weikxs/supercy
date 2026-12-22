//! The X11 shell: GTK 4 for the windows, x11rb for the clipboard events, the shortcut and the
//! paste keys, D-Bus for the tray icon and the Secret Service. Screenshots read the root window
//! with x11rb; the overlay, the annotation editor and the pins are GTK windows (`shots`,
//! `editor`), kept above the others with the window manager hints of `screen`.
//!
//! Threads: GTK runs on the main thread, and so does the tray icon (GIO's D-Bus, in the GTK main
//! loop); the clipboard watcher and the shortcut each wait for X events on a thread of their own
//! and send what happened to the main thread over a channel. Sync runs on the core's threads,
//! which queue notes and wake the main thread the same way; the network watch looks at the
//! networks on a thread of its own, and the history window's pictures are decoded on another.

mod app;
mod clipboard;
mod dialogs;
mod editor;
mod hooks;
mod hotkey;
mod keys;
mod keystore;
mod pictures;
mod popup;
mod screen;
mod shots;
mod sync;
mod tray;

use std::io::Write;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::session;

/// The application id: D-Bus name, desktop file and icon name (as on macOS).
pub const APP_ID: &str = "io.github.weikxs.Supercy";

/// What the other threads tell the main thread.
#[derive(Clone, Debug)]
pub(crate) enum Event {
    /// A clipboard change was handled; the outcome's name, for the test log.
    Recorded(&'static str),
    /// The shortcut was pressed; `previous` is the window in front, to paste into.
    HotKey {
        /// The window in front, if any.
        previous: Option<u32>,
        /// The key event's time, for focusing the history window.
        time: u32,
    },
    /// The screenshot shortcut was pressed.
    CaptureKey,
    /// A tray menu entry or a click on the icon.
    Tray(tray::TrayAction),
    /// Sync or a pairing queued notes for the main thread.
    SyncNote,
    /// A picture of the history window was decoded (`None`: the item has none).
    Picture {
        /// The image item.
        id: String,
        /// The larger picture of the selected row, not a row's thumbnail.
        preview: bool,
        /// The pixels.
        image: Option<crate::image::Rgba>,
    },
}

/// Starts the tray app and runs until Quit; on Wayland it says it needs X11 and quits.
#[must_use]
pub fn run() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = hooks::run_tool(&args) {
        return code;
    }
    let session = session::detect(|name| std::env::var(name).ok());
    app::run(session)
}

/// Milliseconds since 1970.
pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// A line on standard error, for problems the user may want to look into. Never clipboard
/// content and never a key.
pub(crate) fn log(message: &str) {
    let _ = writeln!(std::io::stderr(), "supercy: {message}");
}
