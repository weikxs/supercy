//! Decodes the pictures of the history window on a thread of its own, so scrolling over images
//! never waits for PNG decoding; the decoded pixels go back to the main thread as events.

use std::sync::Arc;
use std::sync::mpsc;

use async_channel::Sender;
use cy_ffi::SupercyEngine;

use super::{Event, log};
use crate::pictures::{self, PREVIEW_PIXELS};

/// What to decode.
enum Request {
    /// A row's thumbnail.
    Thumbnail(String),
    /// The selected image, larger.
    Preview(String),
}

/// Hands requests to the decoding thread.
pub(crate) struct Loader {
    requests: mpsc::Sender<Request>,
}

impl Loader {
    /// Starts the thread; without it, rows simply keep their placeholder icon.
    pub(crate) fn start(engine: Arc<SupercyEngine>, events: Sender<Event>) -> Self {
        let (requests, queue) = mpsc::channel();
        let started = std::thread::Builder::new()
            .name("supercy-pictures".to_owned())
            .spawn(move || serve(&engine, &queue, &events));
        if let Err(error) = started {
            log(&format!("pictures are off: {error}"));
        }
        Self { requests }
    }

    /// Asks for the thumbnail of image item `id`.
    pub(crate) fn thumbnail(&self, id: String) {
        let _ = self.requests.send(Request::Thumbnail(id));
    }

    /// Asks for the larger picture of image item `id`.
    pub(crate) fn preview(&self, id: String) {
        let _ = self.requests.send(Request::Preview(id));
    }
}

/// Decodes what is asked, in order, until the app goes. Of the previews waiting together only
/// the last is decoded: the selection has moved past the others.
fn serve(engine: &SupercyEngine, queue: &mpsc::Receiver<Request>, events: &Sender<Event>) {
    while let Ok(first) = queue.recv() {
        let mut batch = vec![first];
        batch.extend(queue.try_iter());
        let last_preview = batch
            .iter()
            .rposition(|request| matches!(request, Request::Preview(_)));
        for (index, request) in batch.into_iter().enumerate() {
            let event = match request {
                Request::Thumbnail(id) => Event::Picture {
                    image: pictures::thumbnail(engine, &id),
                    id,
                    preview: false,
                },
                Request::Preview(id) if Some(index) == last_preview => Event::Picture {
                    image: pictures::preview(engine, &id, PREVIEW_PIXELS),
                    id,
                    preview: true,
                },
                Request::Preview(_) => continue,
            };
            if events.try_send(event).is_err() {
                return;
            }
        }
    }
}
