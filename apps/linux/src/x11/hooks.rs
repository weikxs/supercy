//! Hooks for the headless smoke test in CI, built only with the `test-hooks` feature (never in
//! a package): an event log the test waits on (`SUPERCY_TEST_LOG`), and `--dump-history`, which
//! opens the store with the key from the Secret Service and lists the newest items. Without the
//! feature both do nothing.

use std::process::ExitCode;

/// Runs a test tool named on the command line; `None` to start the app.
#[cfg(not(feature = "test-hooks"))]
pub(crate) fn run_tool(_args: &[String]) -> Option<ExitCode> {
    None
}

/// Notes an event in the test log.
#[cfg(not(feature = "test-hooks"))]
pub(crate) fn note(_event: &str) {}

/// Runs a test tool named on the command line; `None` to start the app.
#[cfg(feature = "test-hooks")]
pub(crate) fn run_tool(args: &[String]) -> Option<ExitCode> {
    (args.first().map(String::as_str) == Some("--dump-history")).then(dump_history)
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

/// Prints the kind and title of the newest items, one per line; fails when the store does not
/// open (no Secret Service, or no key in it).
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
    ExitCode::SUCCESS
}
