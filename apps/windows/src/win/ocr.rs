//! Text recognition with Windows' own engine (Windows.Media.Ocr), in the languages of the user's
//! profile. It runs on a worker thread; the result is posted back to the app window.

use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::consts::WM_APP;
use crate::image::Rgba;
use crate::ocr::{fit, join_lines};

/// Posted to the app window with the result: `lparam` owns a `Box<Option<String>>`.
pub const WM_TEXT_FOUND: u32 = WM_APP + 3;

/// Recognises the text in `image` on another thread and posts [`WM_TEXT_FOUND`] to `window`.
pub fn recognize_later(image: Rgba, window: HWND) {
    // A window handle is an address the other thread only hands back to PostMessage.
    let target = window as isize;
    std::thread::spawn(move || {
        let found = Box::into_raw(Box::new(recognize(&image)));
        // SAFETY: on success the app window takes ownership of the box (see `take`); otherwise
        // it is freed here.
        unsafe {
            if PostMessageW(target as HWND, WM_TEXT_FOUND, 0, found as LPARAM) == 0 {
                drop(Box::from_raw(found));
            }
        }
    });
}

/// The result carried by a [`WM_TEXT_FOUND`] message.
pub fn take(lparam: LPARAM) -> Option<String> {
    if lparam == 0 {
        return None;
    }
    // SAFETY: the box made in `recognize_later`, posted once and taken once.
    *unsafe { Box::from_raw(lparam as *mut Option<String>) }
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
