use super::super::capture::bitmap_info;
use super::{BASE_DPI, BUTTON_HEIGHT, Editor, GAP, SWATCH, client_rect, dpi, view};
use crate::annotate::Tool;
use crate::annotate::View;
use cy_ffi::AnnotationPoint;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::BeginPaint;
use windows_sys::Win32::Graphics::Gdi::BitBlt;
use windows_sys::Win32::Graphics::Gdi::CreateCompatibleBitmap;
use windows_sys::Win32::Graphics::Gdi::CreateCompatibleDC;
use windows_sys::Win32::Graphics::Gdi::CreatePen;
use windows_sys::Win32::Graphics::Gdi::CreateSolidBrush;
use windows_sys::Win32::Graphics::Gdi::DeleteDC;
use windows_sys::Win32::Graphics::Gdi::DeleteObject;
use windows_sys::Win32::Graphics::Gdi::Ellipse;
use windows_sys::Win32::Graphics::Gdi::EndPaint;
use windows_sys::Win32::Graphics::Gdi::FillRect;
use windows_sys::Win32::Graphics::Gdi::GetStockObject;
use windows_sys::Win32::Graphics::Gdi::LineTo;
use windows_sys::Win32::Graphics::Gdi::MoveToEx;
use windows_sys::Win32::Graphics::Gdi::PAINTSTRUCT;
use windows_sys::Win32::Graphics::Gdi::Polyline;
use windows_sys::Win32::Graphics::Gdi::Rectangle;
use windows_sys::Win32::Graphics::Gdi::SelectObject;
use windows_sys::Win32::Graphics::Gdi::SetStretchBltMode;
use windows_sys::Win32::Graphics::Gdi::StretchDIBits;

pub(super) const SRCCOPY: u32 = 0x00CC_0020;

pub(super) const HALFTONE: i32 = 4;

pub(super) const DIB_RGB_COLORS: u32 = 0;

pub(super) const PS_SOLID: i32 = 0;

pub(super) const PS_DASH: i32 = 1;

pub(super) const PS_DOT: i32 = 2;

/// The selection and crop frames: blue (COLORREF 0x00BBGGRR).
pub(super) const MARK_COLOR: u32 = 0x00FF_7A00;

pub(super) const NULL_BRUSH: i32 = 5;

/// The window's background (COLORREF 0x00BBGGRR).
pub(super) const BACKGROUND: u32 = 0x00F3_F3F3;

/// Draws the background, the image, the shape under way and the colour swatch, through a
/// bitmap so nothing flickers.
pub(super) fn paint(editor: &Editor, window: HWND) {
    let client = client_rect(window);
    let view = view(editor, window);
    let mut paint = PAINTSTRUCT::default();
    let info = bitmap_info(editor.width as i32, editor.height as i32);
    // SAFETY: drawing into a memory bitmap of the client's size, copied to the window between
    // BeginPaint and EndPaint; every GDI object made here is selected out and deleted.
    unsafe {
        let dc = BeginPaint(window, &raw mut paint);
        let memory = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, client.right.max(1), client.bottom.max(1));
        let previous_bitmap = SelectObject(memory, bitmap);
        let background = CreateSolidBrush(BACKGROUND);
        FillRect(memory, &raw const client, background);
        DeleteObject(background);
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
        draw_gesture(editor, memory, view);
        draw_marks(editor, memory, view);
        draw_swatch(editor, memory, window);
        BitBlt(dc, 0, 0, client.right, client.bottom, memory, 0, 0, SRCCOPY);
        SelectObject(memory, previous_bitmap);
        DeleteObject(bitmap);
        DeleteDC(memory);
        EndPaint(window, &raw const paint);
    }
}

/// Outlines the shape under way in the chosen colour (the core renders it once it is added).
pub(super) fn draw_gesture(
    editor: &Editor,
    dc: windows_sys::Win32::Graphics::Gdi::HDC,
    view: View,
) {
    let Some(drag) = &editor.drag else { return };
    let color = editor.palette.color();
    let colorref = u32::from(color.r) | (u32::from(color.g) << 8) | (u32::from(color.b) << 16);
    let width = ((editor.palette.width() * view.scale).round() as i32).max(1);
    let (x0, y0) = view.to_window(drag.start);
    let (x1, y1) = view.to_window(drag.current);
    // SAFETY: the pen and brush are selected out and the pen deleted before returning.
    unsafe {
        let pen = CreatePen(PS_SOLID, width, colorref);
        let old_pen = SelectObject(dc, pen);
        let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        match editor.tool {
            Tool::Rect | Tool::Mosaic | Tool::Blur | Tool::Crop => {
                Rectangle(dc, x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
            }
            Tool::Ellipse => {
                Ellipse(dc, x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
            }
            Tool::Line | Tool::Arrow => {
                MoveToEx(dc, x0, y0, null_mut());
                LineTo(dc, x1, y1);
            }
            Tool::Pen | Tool::Highlighter | Tool::Eraser => {
                let points: Vec<POINT> = drag
                    .points
                    .iter()
                    .map(|point| {
                        let (x, y) = view.to_window(*point);
                        POINT { x, y }
                    })
                    .collect();
                Polyline(
                    dc,
                    points.as_ptr(),
                    i32::try_from(points.len()).unwrap_or(i32::MAX),
                );
            }
            Tool::Step | Tool::Text | Tool::Select => {}
        }
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DeleteObject(pen);
    }
}

/// A dotted frame around the selected shape and a dashed one around the crop box.
pub(super) fn draw_marks(editor: &Editor, dc: windows_sys::Win32::Graphics::Gdi::HDC, view: View) {
    let selection = editor
        .selected
        .and_then(|id| editor.document.selection_bounds(vec![id]));
    for (rect, style) in [(selection, PS_DOT), (editor.document.crop(), PS_DASH)] {
        let Some(rect) = rect else { continue };
        let (left, top) = view.to_window(AnnotationPoint {
            x: rect.x,
            y: rect.y,
        });
        let (right, bottom) = view.to_window(AnnotationPoint {
            x: rect.x + rect.width,
            y: rect.y + rect.height,
        });
        // SAFETY: the pen and brush are selected out and the pen deleted before returning.
        unsafe {
            let pen = CreatePen(style, 1, MARK_COLOR);
            let old_pen = SelectObject(dc, pen);
            let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
            Rectangle(dc, left - 2, top - 2, right + 2, bottom + 2);
            SelectObject(dc, old_brush);
            SelectObject(dc, old_pen);
            DeleteObject(pen);
        }
    }
}

/// A square of the chosen colour, with a border as thick as the chosen width, at the right end
/// of the button rows.
pub(super) fn draw_swatch(
    editor: &Editor,
    dc: windows_sys::Win32::Graphics::Gdi::HDC,
    window: HWND,
) {
    let scale = |size: i32| size * dpi(window) / BASE_DPI;
    let client = client_rect(window);
    let color = editor.palette.color();
    let colorref = u32::from(color.r) | (u32::from(color.g) << 8) | (u32::from(color.b) << 16);
    let side = scale(SWATCH);
    let left = client.right - side - scale(GAP) * 2;
    let top = scale(GAP) + (scale(BUTTON_HEIGHT) - side) / 2;
    let square = RECT {
        left,
        top,
        right: left + side,
        bottom: top + side,
    };
    // SAFETY: the brush is deleted after use.
    unsafe {
        let brush = CreateSolidBrush(colorref);
        FillRect(dc, &raw const square, brush);
        DeleteObject(brush);
    }
}
