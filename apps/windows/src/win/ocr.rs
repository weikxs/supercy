//! Text recognition with Windows' own engine (Windows.Media.Ocr), in the languages of the user's
//! profile. It runs on a worker thread; the result is posted back to the app window.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;

use windows_sys::Win32::Foundation::{HWND, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::consts::WM_APP;
use crate::image::Rgba;
use crate::ocr::{fit, join_lines};

/// Posted to the window that asked once its result is ready; `wparam` is the job's number.
pub const WM_TEXT_FOUND: u32 = WM_APP + 3;

/// What a recognition found.
pub enum Recognized {
    /// This text.
    Text(String),
    /// No text, or recognition is not available.
    Nothing,
}

/// Recognitions under way for one window. Results wait here in shared slots and the message
/// carries only a number, so a message from another process can never make this one touch
/// memory it does not own.
#[derive(Default)]
pub struct Jobs {
    next: usize,
    waiting: HashMap<usize, Arc<OnceLock<Option<String>>>>,
}

impl Jobs {
    /// Recognises the text in `image` on another thread, then posts [`WM_TEXT_FOUND`] to `window`.
    pub fn start(&mut self, image: Rgba, window: HWND) {
        self.next = self.next.wrapping_add(1);
        let token = self.next;
        let slot = Arc::new(OnceLock::new());
        self.waiting.insert(token, Arc::clone(&slot));
        // A window handle is an address the other thread only hands back to PostMessage.
        let target = window as isize;
        std::thread::spawn(move || {
            let _ = slot.set(recognize(&image));
            // SAFETY: plain call; a window that is gone makes it fail harmlessly.
            unsafe { PostMessageW(target as HWND, WM_TEXT_FOUND, token, 0) };
        });
    }

    /// The result for a [`WM_TEXT_FOUND`] message's `wparam`; `None` for a number this window
    /// did not hand out.
    pub fn finish(&mut self, token: WPARAM) -> Option<Recognized> {
        let slot = self.waiting.remove(&token)?;
        Some(match slot.get().cloned().flatten() {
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
