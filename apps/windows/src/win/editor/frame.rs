//! The editor's two window-sized bitmaps, kept between paints: `base` holds the background and
//! the image scaled into place (the slow part, a HALFTONE stretch), `back` is where a frame is
//! put together before it is copied to the window. `base` is made again only when what it shows
//! changes: the window's size, where the image sits, or the rendered image.

use super::super::capture::bitmap_info;
use super::draw::{BACKGROUND, DIB_RGB_COLORS, HALFTONE, SRCCOPY};
use super::{Editor, client_rect, view};
use crate::annotate::View;
use cy_ffi::AnnotationPoint;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::CreateCompatibleBitmap;
use windows_sys::Win32::Graphics::Gdi::CreateCompatibleDC;
use windows_sys::Win32::Graphics::Gdi::DC_BRUSH;
use windows_sys::Win32::Graphics::Gdi::DeleteDC;
use windows_sys::Win32::Graphics::Gdi::DeleteObject;
use windows_sys::Win32::Graphics::Gdi::FillRect;
use windows_sys::Win32::Graphics::Gdi::GetStockObject;
use windows_sys::Win32::Graphics::Gdi::HBITMAP;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::Gdi::SelectObject;
use windows_sys::Win32::Graphics::Gdi::SetDCBrushColor;
use windows_sys::Win32::Graphics::Gdi::SetStretchBltMode;
use windows_sys::Win32::Graphics::Gdi::StretchDIBits;

/// What `base` was drawn for; a different one means it is drawn again.
#[derive(Clone, Copy)]
pub(super) struct FrameKey {
    width: i32,
    height: i32,
    /// Where the image sits and how much it is shrunk.
    view: View,
    /// Counts the renders of the document (`Editor::generation`).
    generation: u64,
}

impl FrameKey {
    pub(super) fn of(editor: &Editor, window: HWND) -> Self {
        let client = client_rect(window);
        Self {
            width: client.right.max(1),
            height: client.bottom.max(1),
            view: view(editor, window),
            generation: editor.generation,
        }
    }
}

/// The two bitmaps, deleted on drop; neither is selected into a device context between paints.
pub(super) struct Frame {
    key: FrameKey,
    pub(super) base: HBITMAP,
    pub(super) back: HBITMAP,
}

impl Frame {
    /// The bitmaps for `key`, compatible with `dc`, with `base` drawn; `None` when Windows has no
    /// memory for them (nothing is kept then).
    pub(super) fn make(editor: &Editor, dc: HDC, key: FrameKey) -> Option<Self> {
        // SAFETY: plain calls; a bitmap made here is deleted on every way out (by `Frame`'s drop
        // once both exist).
        let frame = unsafe {
            let base = CreateCompatibleBitmap(dc, key.width, key.height);
            let back = CreateCompatibleBitmap(dc, key.width, key.height);
            if base.is_null() || back.is_null() {
                for bitmap in [base, back] {
                    if !bitmap.is_null() {
                        DeleteObject(bitmap);
                    }
                }
                return None;
            }
            Self { key, base, back }
        };
        frame.draw_base(editor, dc);
        Some(frame)
    }

    pub(super) fn fits(&self, key: FrameKey) -> bool {
        let old = self.key;
        (old.width, old.height, old.generation) == (key.width, key.height, key.generation)
            && old.view == key.view
    }

    /// The background and the image scaled into place, as the editor always painted them.
    fn draw_base(&self, editor: &Editor, dc: HDC) {
        let view = self.key.view;
        let client = RECT {
            left: 0,
            top: 0,
            right: self.key.width,
            bottom: self.key.height,
        };
        let info = bitmap_info(editor.width as i32, editor.height as i32);
        // SAFETY: drawing into `base` through a memory DC that is emptied and deleted before
        // returning; the stock brush needs no deleting; `composite` matches `info`.
        unsafe {
            let memory = CreateCompatibleDC(dc);
            let previous = SelectObject(memory, self.base);
            SetDCBrushColor(memory, BACKGROUND);
            FillRect(memory, &raw const client, GetStockObject(DC_BRUSH));
            if !editor.composite.is_empty() {
                let (right, bottom) = view.to_window(AnnotationPoint {
                    x: editor.width as f32,
                    y: editor.height as f32,
                });
                SetStretchBltMode(memory, HALFTONE);
                StretchDIBits(
                    memory,
                    view.left,
                    view.top,
                    right - view.left,
                    bottom - view.top,
                    0,
                    0,
                    editor.width as i32,
                    editor.height as i32,
                    editor.composite.as_ptr().cast(),
                    &raw const info,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
            }
            SelectObject(memory, previous);
            DeleteDC(memory);
        }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        // SAFETY: both bitmaps are ours, selected into no DC (paints select them out), deleted
        // once.
        unsafe {
            DeleteObject(self.base);
            DeleteObject(self.back);
        }
    }
}
