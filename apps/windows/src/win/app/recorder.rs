//! Recording copies off the window thread: turning a large bitmap into PNG takes a while, and the
//! history window and the shortcuts must keep answering meanwhile.
//!
//! The clipboard is read on the window thread (it must be); the snapshot is made and handed to
//! the core on one worker thread, in the order the copies came, which then posts a registered
//! message to the app window so it schedules the next expiry.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, OnceLock};
use std::thread;

use cy_ffi::{SourceApp, SupercyEngine};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, RegisterWindowMessageW};

use crate::snapshot::{self, Content, Format};
use crate::text::wide;

/// The name of the message posted once a copy is recorded.
const RECORDED_NAME: &str = "SupercyCopyRecorded";

/// The message posted to the app window once a copy is recorded; 0 when Windows refused to
/// register it (copies are then recorded on the window thread).
pub(super) fn recorded_message() -> u32 {
    static RECORDED: OnceLock<u32> = OnceLock::new();
    *RECORDED.get_or_init(|| {
        let name = wide(RECORDED_NAME);
        // SAFETY: `name` is NUL-terminated.
        unsafe { RegisterWindowMessageW(name.as_ptr()) }
    })
}

/// Whether `message` says a copy was recorded.
pub(super) fn is_recorded(message: u32) -> bool {
    message != 0 && message == recorded_message()
}

/// One copy to record.
struct Recording {
    formats: Vec<(Format, Content)>,
    source: Option<SourceApp>,
    at_ms: u64,
}

/// The worker that records copies.
pub(super) struct Recorder {
    engine: Arc<SupercyEngine>,
    /// `None` when the worker could not start: copies are then recorded on the caller's thread.
    copies: Option<Sender<Recording>>,
}

impl Recorder {
    /// Starts the worker; it posts [`recorded_message`] to `window` after each copy, and ends
    /// with the recorder.
    pub(super) fn start(window: HWND, engine: Arc<SupercyEngine>) -> Self {
        let recorded = recorded_message();
        let (copies, received) = channel::<Recording>();
        // A window handle is only a number to the worker, which posts to it.
        let target = window as usize;
        let worker_engine = Arc::clone(&engine);
        let spawned = (recorded != 0)
            .then(|| {
                thread::Builder::new()
                    .name("recorder".into())
                    .spawn(move || {
                        for copy in received {
                            record(&worker_engine, copy);
                            // SAFETY: posting a plain message; a window that is gone only makes
                            // the call fail.
                            unsafe { PostMessageW(target as HWND, recorded, 0, 0) };
                        }
                    })
                    .ok()
            })
            .flatten();
        Self {
            engine,
            copies: spawned.map(|_| copies),
        }
    }

    /// Records a copy read from the clipboard; true when it went to the worker, false when it
    /// was recorded here (the caller then schedules the next expiry itself).
    pub(super) fn record(
        &self,
        formats: Vec<(Format, Content)>,
        source: Option<SourceApp>,
        at_ms: u64,
    ) -> bool {
        let copy = Recording {
            formats,
            source,
            at_ms,
        };
        let copy = match &self.copies {
            Some(copies) => match copies.send(copy) {
                Ok(()) => return true,
                Err(unsent) => unsent.0,
            },
            None => copy,
        };
        record(&self.engine, copy);
        false
    }
}

fn record(engine: &SupercyEngine, copy: Recording) {
    let snapshot = snapshot::snapshot(copy.formats, copy.source, copy.at_ms);
    // A copy the core refuses (paused, ignored app, a failure) is not recorded; nothing to tell.
    let _ = engine.ingest(snapshot);
}
