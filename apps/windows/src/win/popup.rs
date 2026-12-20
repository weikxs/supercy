//! The history window: a search field, the list and a line of key hints, in plain Win32
//! controls. It only shows things; `app` decides what.

use std::cell::Cell;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontIndirectW, DeleteObject, GetStockObject, HFONT, MonitorFromPoint, RDW_ERASE,
    RDW_FRAME, RDW_INVALIDATE, RedrawWindow,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, SystemParametersInfoForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetWindowTextLengthW, GetWindowTextW, IsChild, IsWindowVisible,
    MoveWindow, NONCLIENTMETRICSW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowTextW, ShowWindow,
};

use super::consts::{
    DEFAULT_GUI_FONT, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, GWLP_USERDATA,
    LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT, LB_SETCURSEL, LBS_NOINTEGRALHEIGHT, LBS_NOTIFY,
    MONITOR_DEFAULTTONEAREST, SW_HIDE, SW_SHOW, WM_SETFONT, WM_SETREDRAW, WS_BORDER, WS_CHILD,
    WS_EX_CLIENTEDGE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
    WS_VSCROLL,
};
use super::system::{instance, work_area};
use crate::text::{crlf, from_wide, wide};

/// Control ids, as `WM_COMMAND` reports them.
pub const SEARCH_ID: usize = 101;
pub const LIST_ID: usize = 102;

/// Sizes at 100 % (96 dpi), scaled to the monitor.
const WIDTH: i32 = 760;
/// Percent of the width the list takes beside the preview.
const LIST_SHARE: i32 = 55;
const HEIGHT: i32 = 440;
const MARGIN: i32 = 8;
const SEARCH_HEIGHT: i32 = 26;
const HINTS_HEIGHT: i32 = 20;
pub(super) const BASE_DPI: i32 = 96;
/// `SPI_GETNONCLIENTMETRICS`: the fonts Windows uses for messages.
const SPI_GETNONCLIENTMETRICS: u32 = 0x0029;
/// `MDT_EFFECTIVE_DPI`: the DPI the user's scaling setting gives the monitor.
const MDT_EFFECTIVE_DPI: i32 = 0;

/// The window and its controls.
pub struct Popup {
    window: HWND,
    search: HWND,
    list: HWND,
    /// The selected item's full text, read only.
    preview: HWND,
    hints: HWND,
    /// The controls' font, made for the DPI of the monitor the window was last shown on.
    font: Cell<HFONT>,
    font_dpi: Cell<u32>,
}

impl Popup {
    /// Creates the hidden window of `class`; `app` is stored for the window procedure.
    pub fn create(class: &[u16], app: isize, title: &str, hints: &str) -> Option<Self> {
        let window = create(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class,
            title,
            WS_POPUP | WS_BORDER,
            null_mut(),
            0,
        );
        if window.is_null() {
            return None;
        }
        // SAFETY: `window` was just created; the pointer stays valid until the app clears it.
        unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, app) };
        let child = WS_CHILD | WS_VISIBLE | WS_TABSTOP;
        let edit = wide("EDIT");
        let search = create(
            WS_EX_CLIENTEDGE,
            &edit,
            "",
            child | ES_AUTOHSCROLL,
            window,
            SEARCH_ID,
        );
        let listbox = wide("LISTBOX");
        let list = create(
            WS_EX_CLIENTEDGE,
            &listbox,
            "",
            child | WS_VSCROLL | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT,
            window,
            LIST_ID,
        );
        let preview = create(
            WS_EX_CLIENTEDGE,
            &edit,
            "",
            WS_CHILD | WS_VISIBLE | WS_VSCROLL | ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL,
            window,
            0,
        );
        let label = wide("STATIC");
        let hints = create(0, &label, hints, WS_CHILD | WS_VISIBLE, window, 0);
        let font = message_font(BASE_DPI as u32);
        for control in [search, list, preview, hints] {
            // SAFETY: the controls are children of `window`; the font outlives them (deleted on drop).
            unsafe { SendMessageW(control, WM_SETFONT, font as usize, 1) };
        }
        Some(Self {
            window,
            search,
            list,
            preview,
            hints,
            font: Cell::new(font),
            font_dpi: Cell::new(BASE_DPI as u32),
        })
    }

    /// Whether `window` is this window or one of its controls (keys go to the app then).
    pub fn owns(&self, window: HWND) -> bool {
        // SAFETY: plain checks on handles.
        window == self.window || unsafe { IsChild(self.window, window) } != 0
    }

    /// The window itself (the screenshot run draws it).
    pub fn window(&self) -> HWND {
        self.window
    }

    /// Whether the window is the given one.
    pub fn is(&self, window: HWND) -> bool {
        window == self.window
    }

    pub fn is_visible(&self) -> bool {
        // SAFETY: plain check.
        (unsafe { IsWindowVisible(self.window) }) != 0
    }

    /// Shows the window near `point` on its monitor, inside the work area, with the search field
    /// focused and empty.
    pub fn show_at(&self, point: POINT) {
        self.set_search("");
        let area = work_area(point);
        // The monitor the window opens on decides its size and font, not the one it was on.
        let dpi = monitor_dpi(point);
        self.use_font_for(dpi);
        let dpi = dpi as i32;
        let scale = |size: i32| size * dpi / BASE_DPI;
        let (width, height) = (
            scale(WIDTH).min(area.right - area.left),
            scale(HEIGHT).min(area.bottom - area.top),
        );
        let x = point.x.clamp(area.left, area.right - width);
        let y = point.y.clamp(area.top, area.bottom - height);
        let (margin, search, hints) = (scale(MARGIN), scale(SEARCH_HEIGHT), scale(HINTS_HEIGHT));
        let inner = width - 2 * margin;
        let list_top = margin + search + margin;
        let list_height = height - list_top - hints - 2 * margin;
        // The list takes the left half (a little more), the preview the rest.
        let list_width = inner * LIST_SHARE / 100;
        let preview_left = margin + list_width + margin;
        let preview_width = width - preview_left - margin;
        // SAFETY: plain calls on our own windows.
        unsafe {
            MoveWindow(self.window, x, y, width, height, 0);
            MoveWindow(self.search, margin, margin, inner, search, 0);
            MoveWindow(self.list, margin, list_top, list_width, list_height, 0);
            MoveWindow(
                self.preview,
                preview_left,
                list_top,
                preview_width,
                list_height,
                0,
            );
            MoveWindow(self.hints, margin, height - hints - margin, inner, hints, 0);
            ShowWindow(self.window, SW_SHOW);
            SetForegroundWindow(self.window);
            SetFocus(self.search);
        }
    }

    pub fn hide(&self) {
        // SAFETY: plain call.
        unsafe { ShowWindow(self.window, SW_HIDE) };
    }

    /// The text in the search field.
    pub fn search_text(&self) -> String {
        // SAFETY: the buffer holds the length plus the NUL.
        unsafe {
            let length = GetWindowTextLengthW(self.search).max(0);
            let mut buffer = vec![0u16; length as usize + 1];
            let written = GetWindowTextW(self.search, buffer.as_mut_ptr(), length + 1).max(0);
            from_wide(&buffer[..written as usize])
        }
    }

    /// Makes the controls' font for `dpi` when it changed since the last time.
    fn use_font_for(&self, dpi: u32) {
        if self.font_dpi.get() == dpi {
            return;
        }
        let font = message_font(dpi);
        // SAFETY: the controls are ours; the old font is deleted after none uses it any more.
        unsafe {
            for control in [self.search, self.list, self.preview, self.hints] {
                SendMessageW(control, WM_SETFONT, font as usize, 1);
            }
            DeleteObject(self.font.replace(font));
        }
        self.font_dpi.set(dpi);
    }

    /// Shows `text` in the preview.
    pub fn set_preview(&self, text: &str) {
        let text = wide(&crlf(text));
        // SAFETY: `text` is NUL-terminated.
        unsafe { SetWindowTextW(self.preview, text.as_ptr()) };
    }

    /// Replaces the key hints (after the language changed).
    pub fn set_hints(&self, hints: &str) {
        let text = wide(hints);
        // SAFETY: `text` is NUL-terminated.
        unsafe { SetWindowTextW(self.hints, text.as_ptr()) };
    }

    /// Puts `text` in the search field (the app only empties it; the screenshot run types).
    pub fn set_search(&self, text: &str) {
        let text = wide(text);
        // SAFETY: `text` is NUL-terminated.
        unsafe { SetWindowTextW(self.search, text.as_ptr()) };
    }

    /// Lists `rows` and selects `selected`; `empty` is shown when there are none. The list is
    /// drawn once, after it is filled, not after every row.
    pub fn fill(&self, rows: &[String], selected: Option<usize>, empty: &str) {
        // SAFETY: plain message on our own list.
        unsafe { SendMessageW(self.list, WM_SETREDRAW, 0, 0) };
        self.add_rows(rows, empty);
        if !rows.is_empty()
            && let Some(row) = selected
        {
            self.select(row);
        }
        // SAFETY: plain calls on our own list; the frame takes the scroll bar along.
        unsafe {
            SendMessageW(self.list, WM_SETREDRAW, 1, 0);
            RedrawWindow(
                self.list,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_FRAME,
            );
        }
    }

    /// Replaces the list's rows with `rows`, or with `empty` alone when there are none.
    fn add_rows(&self, rows: &[String], empty: &str) {
        // SAFETY: the strings are NUL-terminated and copied by the list box.
        unsafe {
            SendMessageW(self.list, LB_RESETCONTENT, 0, 0);
            if rows.is_empty() {
                let text = wide(empty);
                SendMessageW(self.list, LB_ADDSTRING, 0, text.as_ptr() as isize);
                return;
            }
            for row in rows {
                let text = wide(row);
                SendMessageW(self.list, LB_ADDSTRING, 0, text.as_ptr() as isize);
            }
        }
    }

    /// Highlights `row` and scrolls it into view.
    pub fn select(&self, row: usize) {
        // SAFETY: plain message; an index past the end clears the selection.
        unsafe { SendMessageW(self.list, LB_SETCURSEL, row, 0) };
    }

    /// The highlighted row.
    pub fn selection(&self) -> Option<usize> {
        // SAFETY: plain message; LB_ERR (-1) means none.
        let row = unsafe { SendMessageW(self.list, LB_GETCURSEL, 0, 0) };
        usize::try_from(row).ok()
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: the window and the font are ours and destroyed once.
        unsafe {
            DestroyWindow(self.window);
            DeleteObject(self.font.get());
        }
    }
}

pub(super) fn create(
    ex_style: u32,
    class: &[u16],
    title: &str,
    style: u32,
    parent: HWND,
    id: usize,
) -> HWND {
    let title = wide(title);
    // SAFETY: `class` and `title` are NUL-terminated; a child's menu argument is its id.
    unsafe {
        CreateWindowExW(
            ex_style,
            class.as_ptr(),
            title.as_ptr(),
            style,
            0,
            0,
            0,
            0,
            parent,
            id as *mut core::ffi::c_void,
            instance(),
            null(),
        )
    }
}

/// The effective DPI of the monitor at `point`; 96 when Windows cannot tell.
pub(super) fn monitor_dpi(point: POINT) -> u32 {
    let (mut x, mut y) = (0u32, 0u32);
    // SAFETY: the nearest monitor always exists; valid out pointers.
    let read = unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut x, &raw mut y)
    } == 0;
    if read && x > 0 { x } else { BASE_DPI as u32 }
}

/// The font Windows uses in message boxes (Segoe UI at the user's size) at `dpi`, or the stock
/// GUI font.
pub(super) fn message_font(dpi: u32) -> HFONT {
    // SAFETY: the metrics struct is plain data, zero is a valid start, and its size is set.
    unsafe {
        let mut metrics: NONCLIENTMETRICSW = std::mem::zeroed();
        metrics.cbSize = size_of::<NONCLIENTMETRICSW>() as u32;
        let read = SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            (&raw mut metrics).cast(),
            0,
            dpi,
        ) != 0;
        let font = if read {
            CreateFontIndirectW(&raw const metrics.lfMessageFont)
        } else {
            null_mut()
        };
        if font.is_null() {
            GetStockObject(DEFAULT_GUI_FONT)
        } else {
            font
        }
    }
}
