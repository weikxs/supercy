//! Hooks for the headless smoke test in CI, built only with the `test-hooks` feature (never in
//! a package): an event log the test waits on (`SUPERCY_TEST_LOG`), `--dump-history`, which
//! opens the store with the key from the Secret Service and lists the newest items and the
//! snippets, `--test-watcher`, a stand-in for a panel's `StatusNotifierWatcher`, a pairing
//! driven without clicks (`SUPERCY_TEST_SYNC`, see [`sync_test`]), `--png-pixel`, which reads a
//! pixel of a PNG file, and one rectangle drawn in the first annotation editor that opens
//! (`SUPERCY_TEST_ANNOTATE`). Without the feature they all do nothing.

#[cfg(feature = "test-hooks")]
mod watcher;

use std::path::PathBuf;
use std::process::ExitCode;

/// A pairing the sync smoke test asks for: `SUPERCY_TEST_SYNC=add:<file>` opens a pairing window
/// and writes its QR text to the file; `join:<file>` waits for the file and joins with it. Both
/// answer the check code by themselves, then switch sync and writing to the clipboard on.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(
    not(feature = "test-hooks"),
    allow(dead_code, reason = "made by the test hooks only")
)]
pub(crate) struct SyncTest {
    /// This instance opens the window (otherwise it joins).
    pub(crate) add: bool,
    /// Where the QR text goes.
    pub(crate) file: PathBuf,
}

/// The pairing the smoke test asks for; never one without the feature.
#[cfg(not(feature = "test-hooks"))]
pub(crate) fn sync_test() -> Option<SyncTest> {
    None
}

/// Hands the QR text to the joining instance; nothing without the feature.
#[cfg(not(feature = "test-hooks"))]
pub(crate) fn hand_over(_test: &SyncTest, _qr_text: &str) {}

/// Runs a test tool named on the command line; `None` to start the app.
#[cfg(not(feature = "test-hooks"))]
pub(crate) fn run_tool(_args: &[String]) -> Option<ExitCode> {
    None
}

/// Notes an event in the test log.
#[cfg(not(feature = "test-hooks"))]
pub(crate) fn note(_event: &str) {}

/// Whether the editor opening now draws the smoke test's rectangle; never without the feature.
#[cfg(not(feature = "test-hooks"))]
pub(crate) fn annotate_test() -> bool {
    false
}

/// Whether the editor opening now draws the smoke test's rectangle: the first one, when
/// `SUPERCY_TEST_ANNOTATE` is set.
#[cfg(feature = "test-hooks")]
pub(crate) fn annotate_test() -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    static DRAWN: AtomicBool = AtomicBool::new(false);
    std::env::var_os("SUPERCY_TEST_ANNOTATE").is_some() && !DRAWN.swap(true, Ordering::SeqCst)
}

/// Runs a test tool named on the command line; `None` to start the app.
#[cfg(feature = "test-hooks")]
pub(crate) fn run_tool(args: &[String]) -> Option<ExitCode> {
    match args.first().map(String::as_str) {
        Some("--dump-history") => Some(dump_history()),
        Some("--test-watcher") => Some(watcher::run(args.get(1).map(String::as_str))),
        Some("--png-pixel") => Some(png_pixel(&args[1..])),
        _ => None,
    }
}

/// Notes an event in the test log, one line each.
#[cfg(feature = "test-hooks")]
pub(crate) fn note(event: &str) {
    use std::io::Write;
    let Some(path) = std::env::var_os("SUPERCY_TEST_LOG") else {
        return;
    };
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path);
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{event}");
    }
}

/// The pairing the smoke test asks for in `SUPERCY_TEST_SYNC`.
#[cfg(feature = "test-hooks")]
pub(crate) fn sync_test() -> Option<SyncTest> {
    let value = std::env::var("SUPERCY_TEST_SYNC").ok()?;
    let (role, file) = value.split_once(':')?;
    let add = match role {
        "add" => true,
        "join" => false,
        _ => return None,
    };
    Some(SyncTest {
        add,
        file: PathBuf::from(file),
    })
}

/// Writes the QR text for the joining instance, whole (written aside, then renamed).
#[cfg(feature = "test-hooks")]
pub(crate) fn hand_over(test: &SyncTest, qr_text: &str) {
    let aside = test.file.with_extension("part");
    let written =
        std::fs::write(&aside, qr_text).and_then(|()| std::fs::rename(&aside, &test.file));
    note(if written.is_ok() {
        "invite"
    } else {
        "invite-failed"
    });
}

/// `--png-pixel <file> <x> <y>`: prints the PNG's width and height and the RGBA of that pixel,
/// separated by spaces.
#[cfg(feature = "test-hooks")]
fn png_pixel(args: &[String]) -> ExitCode {
    use std::io::Write;

    let [file, x, y] = args else {
        super::log("usage: --png-pixel <file> <x> <y>");
        return ExitCode::FAILURE;
    };
    let (Ok(x), Ok(y)) = (x.parse::<u32>(), y.parse::<u32>()) else {
        super::log("the pixel's position is not a number");
        return ExitCode::FAILURE;
    };
    let Some(image) = std::fs::read(file)
        .ok()
        .and_then(|png| crate::image::decode_png(&png))
    else {
        super::log("no PNG image there");
        return ExitCode::FAILURE;
    };
    let index = (u64::from(y) * u64::from(image.width) + u64::from(x)) * 4;
    let pixel = usize::try_from(index)
        .ok()
        .filter(|_| x < image.width && y < image.height)
        .and_then(|start| image.pixels.get(start..start + 4));
    let Some(pixel) = pixel else {
        super::log("the pixel is outside the image");
        return ExitCode::FAILURE;
    };
    let _ = writeln!(
        std::io::stdout().lock(),
        "{} {} {} {} {} {}",
        image.width,
        image.height,
        pixel[0],
        pixel[1],
        pixel[2],
        pixel[3]
    );
    ExitCode::SUCCESS
}

/// Prints the kind and title of the newest items, one per line, then each snippet (`Snippet`,
/// its group and its text); fails when the store does not open (no Secret Service, or no key
/// in it).
#[cfg(feature = "test-hooks")]
fn dump_history() -> ExitCode {
    use std::io::Write;
    use std::sync::Arc;

    use cy_ffi::SupercyEngine;

    use crate::dirs::Dirs;
    use crate::history::row_title;

    let Some(dirs) = Dirs::resolve(|name| std::env::var(name).ok()) else {
        super::log("no home folder");
        return ExitCode::FAILURE;
    };
    let path = dirs.data.to_string_lossy().into_owned();
    let engine = match SupercyEngine::open(
        path,
        Arc::new(super::keystore::SecretServiceKeystore),
        super::now_ms(),
    ) {
        Ok(engine) => engine,
        Err(error) => {
            super::log(&format!("the history did not open: {error}"));
            return ExitCode::from(2);
        }
    };
    let items = engine.list(None, 0, 50).unwrap_or_default();
    let mut out = std::io::stdout().lock();
    for item in &items {
        let _ = writeln!(out, "{:?}\t{}", item.kind, row_title(item, 200, "image"));
    }
    for group in engine.snippet_groups().unwrap_or_default() {
        for snippet in engine.snippets(group.id).unwrap_or_default() {
            let _ = writeln!(out, "Snippet\t{}\t{}", group.name, snippet.text);
        }
    }
    ExitCode::SUCCESS
}
