use super::frame::{Frame, FrameKey};
use super::{BASE_DPI, BUTTON_HEIGHT, Editor, GAP, SWATCH, client_rect, dpi, view};
use crate::annotate::Tool;
use crate::annotate::View;
use crate::repaint::Bounds;
use cy_ffi::AnnotationPoint;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::BeginPaint;
use windows_sys::Win32::Graphics::Gdi::BitBlt;
use windows_sys::Win32::Graphics::Gdi::CreateCompatibleDC;
use windows_sys::Win32::Graphics::Gdi::CreatePen;
use windows_sys::Win32::Graphics::Gdi::DC_BRUSH;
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
use windows_sys::Win32::Graphics::Gdi::SetDCBrushColor;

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

/// Pixels repainted beyond the outline's pen, for its joins and line ends.
const GESTURE_SLACK: i32 = 2;

/// Copies the cached background and image (`Frame`, drawn again only when it changed), then
/// draws the shape under way, the marks and the colour swatch over it, through the back bitmap so
/// nothing flickers. Only the part of the window Windows asks for is copied.
pub(super) fn paint(editor: &Editor, window: HWND) {
    let view = view(editor, window);
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: drawing into our cached bitmaps, copied to the window between BeginPaint and
    // EndPaint; each is selected into its memory DC only for this paint and selected out before
    // the DCs are deleted.
    unsafe {
        let dc = BeginPaint(window, &raw mut paint);
        let key = FrameKey::of(editor, window);
        let mut frame = editor.frame.borrow_mut();
        if !frame.as_ref().is_some_and(|frame| frame.fits(key)) {
            // The old bitmaps go first, so the two sets are never alive at once.
            *frame = None;
            *frame = Frame::make(editor, window, dc, key);
        }
        if let Some(frame) = frame.as_ref() {
            let area = paint.rcPaint;
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            let base = CreateCompatibleDC(dc);
            let back = CreateCompatibleDC(dc);
            let previous_base = SelectObject(base, frame.base);
            let previous_back = SelectObject(back, frame.back);
            BitBlt(
                back, area.left, area.top, width, height, base, area.left, area.top, SRCCOPY,
            );
            draw_gesture(editor, back, view);
            draw_marks(editor, back, view);
            draw_swatch(editor, back, window);
            BitBlt(
                dc, area.left, area.top, width, height, back, area.left, area.top, SRCCOPY,
            );
            SelectObject(back, previous_back);
            SelectObject(base, previous_base);
            DeleteDC(back);
            DeleteDC(base);
        }
        EndPaint(window, &raw const paint);
    }
}

/// The part of the window the outline of the drag under way covers, its pen included; `None`
/// without a drag.
pub(super) fn gesture_bounds(editor: &Editor, view: View) -> Option<Bounds> {
    let drag = editor.drag.as_ref()?;
    let to_window = |point: &AnnotationPoint| view.to_window(*point);
    let bounds = if editor.tool.is_stroke() {
        Bounds::around(drag.points.iter().map(to_window))?
    } else {
        Bounds::between(to_window(&drag.start), to_window(&drag.current))
    };
    Some(bounds.inflate(pen_width(editor, view) + GESTURE_SLACK))
}

/// The outline's pen, in window pixels.
fn pen_width(editor: &Editor, view: View) -> i32 {
    ((editor.palette.width() * view.scale).round() as i32).max(1)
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
    let width = pen_width(editor, view);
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
    // SAFETY: the DC's own brush, a stock object, needs no deleting.
    unsafe {
        SetDCBrushColor(dc, colorref);
        FillRect(dc, &raw const square, GetStockObject(DC_BRUSH));
    }
}
