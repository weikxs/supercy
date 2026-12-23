//! Text recognition with Windows' own engine (Windows.Media.Ocr), in the languages of the user's
//! profile. It runs on a worker thread; the result is posted back to the app window.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;

use windows_sys::Win32::Foundation::{HWND, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::consts::WM_TEXT_FOUND;
use crate::image::Rgba;
use crate::ocr::{fit, join_lines};

/// What a recognition found.
pub enum Recognized {
    /// This text.
    Text(String),
    /// No text, or recognition is not available.
    Nothing,
}

/// The most recognitions under way for one window; another one asked for meanwhile is not
/// started (each holds an image and a thread).
const MAX_JOBS: usize = 4;

/// Where a worker leaves its result.
#[derive(Default)]
struct Slot {
    result: OnceLock<Option<String>>,
    /// The result's message could not be posted, so it will never be collected.
    lost: AtomicBool,
}

/// Recognitions under way for one window. Results wait here in shared slots and the message
/// carries only a number, so a message from another process can never make this one touch
/// memory it does not own.
#[derive(Default)]
pub struct Jobs {
    next: usize,
    waiting: HashMap<usize, Arc<Slot>>,
}

impl Jobs {
    /// Recognises the text in `image` on another thread, then posts [`WM_TEXT_FOUND`] to `window`.
    /// Nothing starts while [`MAX_JOBS`] recognitions are under way or no thread can be made.
    pub fn start(&mut self, image: Rgba, window: HWND) {
        let Some((token, slot)) = self.admit() else {
            return;
        };
        // A window handle is an address the other thread only hands back to PostMessage.
        let target = window as isize;
        let worker = Arc::clone(&slot);
        let spawned = std::thread::Builder::new()
            .name("text recognition".into())
            .spawn(move || {
                let _ = worker.result.set(recognize(&image));
                // SAFETY: plain call; a window that is gone makes it fail harmlessly.
                let posted = unsafe { PostMessageW(target as HWND, WM_TEXT_FOUND, token, 0) };
                if posted == 0 {
                    worker.lost.store(true, Ordering::Release);
                }
            });
        if spawned.is_err() {
            self.waiting.remove(&token);
        }
    }

    /// A number and a slot for a new recognition, after dropping those whose result can never
    /// arrive; `None` while [`MAX_JOBS`] are under way.
    fn admit(&mut self) -> Option<(usize, Arc<Slot>)> {
        self.waiting
            .retain(|_, slot| !slot.lost.load(Ordering::Acquire));
        if self.waiting.len() >= MAX_JOBS {
            return None;
        }
        self.next = self.next.wrapping_add(1);
        let slot = Arc::new(Slot::default());
        self.waiting.insert(self.next, Arc::clone(&slot));
        Some((self.next, slot))
    }

    /// The result for a [`WM_TEXT_FOUND`] message's `wparam`; `None` for a number this window
    /// did not hand out.
    pub fn finish(&mut self, token: WPARAM) -> Option<Recognized> {
        let slot = self.waiting.remove(&token)?;
        Some(match slot.result.get().cloned().flatten() {
            Some(text) => Recognized::Text(text),
            None => Recognized::Nothing,
        })
    }
}

/// The text in `image`, line by line; `None` when there is none or recognition is unavailable
/// (no recognition language installed).
fn recognize(image: &Rgba) -> Option<String> {
    let image = fit(image);
    let bgra: Vec<u8> = image
        .pixels
        .chunks_exact(4)
        .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]])
        .collect();
    let buffer = CryptographicBuffer::CreateFromByteArray(&bgra).ok()?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        i32::try_from(image.width).ok()?,
        i32::try_from(image.height).ok()?,
    )
    .ok()?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().ok()?;
    let result = engine.RecognizeAsync(&bitmap).ok()?.get().ok()?;
    let lines = result.Lines().ok()?;
    let text = join_lines(
        lines
            .into_iter()
            .filter_map(|line| line.Text().ok().map(|text| text.to_string_lossy())),
    );
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognitions_are_bounded_and_lost_ones_are_dropped() {
        let mut jobs = Jobs::default();
        let admitted: Vec<(usize, Arc<Slot>)> =
            (0..MAX_JOBS).filter_map(|_| jobs.admit()).collect();
        assert_eq!(admitted.len(), MAX_JOBS);
        assert!(jobs.admit().is_none(), "no more than MAX_JOBS at once");

        let (lost_token, lost) = &admitted[0];
        lost.lost.store(true, Ordering::Release);
        let (token, slot) = jobs.admit().expect("a lost job frees its place");
        assert!(
            jobs.finish(*lost_token).is_none(),
            "a lost job is forgotten"
        );

        let _ = slot.result.set(Some("text".to_owned()));
        assert!(matches!(jobs.finish(token), Some(Recognized::Text(text)) if text == "text"));
        assert!(jobs.finish(token).is_none(), "a result is taken once");
        assert!(jobs.finish(0).is_none());
    }
}
