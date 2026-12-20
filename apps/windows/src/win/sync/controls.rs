//! The plain Win32 controls of the sync windows: a top-level window with dialog keys (Tab, Enter,
//! Esc), and small safe wrappers for its buttons, fields, labels and lists.

use std::cell::RefCell;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{DeleteObject, HFONT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetAncestor, GetClientRect, GetWindowTextLengthW,
    GetWindowTextW, IsDialogMessageW, MSG, MoveWindow, SendMessageW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowTextW, ShowWindow,
};

use crate::text::{crlf, from_wide, wide};
use crate::win::consts::{
    BM_GETCHECK, BM_SETCHECK, BST_CHECKED, GA_ROOT, GWLP_USERDATA, LB_ADDSTRING, LB_GETCURSEL,
    LB_RESETCONTENT, LB_SETCURSEL, SW_HIDE, SW_SHOW, WM_SETFONT, WS_CAPTION, WS_CHILD,
    WS_EX_CONTROLPARENT, WS_MINIMIZEBOX, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};
use crate::win::popup::{BASE_DPI, create, message_font, monitor_dpi};
use crate::win::system::{cursor, work_area};

thread_local! {
    /// The sync windows open now, whose keys go through `IsDialogMessageW`.
    static DIALOGS: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
}

/// Lets the sync window that owns `msg` handle Tab, Enter and Esc; true when it did.
pub fn dialog_key(msg: &MSG) -> bool {
    if msg.hwnd.is_null() {
        return false;
    }
    // SAFETY: plain call; a window that is gone gives null.
    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    let ours = DIALOGS.with(|dialogs| dialogs.borrow().contains(&(root as isize)));
    // SAFETY: `root` is one of our open windows and `msg` came from GetMessageW.
    ours && unsafe { IsDialogMessageW(root, msg) } != 0
}

/// A top-level window of the app's class with its controls' font, scaled for the monitor it
/// opens on. Destroyed with its controls when dropped.
pub struct Form {
    window: HWND,
    font: HFONT,
    dpi: i32,
}

impl Form {
    /// Opens a window titled `title` of `width` × `height` (at 96 dpi), centred on the monitor
    /// under the pointer; `app` is stored for the shared window procedure.
    pub fn open(class: &[u16], app: isize, title: &str, width: i32, height: i32) -> Option<Self> {
        let point = cursor();
        let dpi = monitor_dpi(point);
        let scale = |size: i32| size * dpi as i32 / BASE_DPI;
        let area = work_area(point);
        let (width, height) = (
            scale(width).min(area.right - area.left),
            scale(height).min(area.bottom - area.top),
        );
        let x = area.left + (area.right - area.left - width) / 2;
        let y = area.top + (area.bottom - area.top - height) / 2;
        let title = wide(title);
        // SAFETY: `class` is registered and both strings are NUL-terminated.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_CONTROLPARENT,
                class.as_ptr(),
                title.as_ptr(),
                WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
                x,
                y,
                width,
                height,
                null_mut(),
                null_mut(),
                crate::win::system::instance(),
                null(),
            )
        };
        if window.is_null() {
            return None;
        }
        // SAFETY: `window` was just created; the pointer stays valid until the app clears it.
        unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, app) };
        DIALOGS.with(|dialogs| dialogs.borrow_mut().push(window as isize));
        Some(Self {
            window,
            font: message_font(dpi),
            dpi: dpi as i32,
        })
    }

    /// The window.
    pub fn window(&self) -> HWND {
        self.window
    }

    /// `size` at 96 dpi in this window's pixels.
    pub fn scale(&self, size: i32) -> i32 {
        size * self.dpi / BASE_DPI
    }

    /// The inner width, in pixels.
    pub fn client_width(&self) -> i32 {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `rect` is a valid out pointer.
        unsafe { GetClientRect(self.window, &raw mut rect) };
        rect.right - rect.left
    }

    /// Adds a control of `class` (`BUTTON`, `EDIT`, `STATIC`, `LISTBOX`) with `style` added to a
    /// visible child's.
    pub fn control(&self, class: &str, text: &str, style: u32, ex_style: u32, id: usize) -> HWND {
        let class = wide(class);
        let control = create(
            ex_style,
            &class,
            text,
            WS_CHILD | WS_VISIBLE | style,
            self.window,
            id,
        );
        // SAFETY: the control is a child of our window; the font outlives it (deleted on drop).
        unsafe { SendMessageW(control, WM_SETFONT, self.font as usize, 0) };
        control
    }

    /// A control that takes the focus with Tab.
    pub fn tab_control(
        &self,
        class: &str,
        text: &str,
        style: u32,
        ex_style: u32,
        id: usize,
    ) -> HWND {
        self.control(class, text, style | WS_TABSTOP, ex_style, id)
    }

    /// Shows the window in front.
    pub fn show(&self, focus: HWND) {
        // SAFETY: plain calls on our own windows.
        unsafe {
            ShowWindow(self.window, SW_SHOW);
            SetForegroundWindow(self.window);
            if !focus.is_null() {
                SetFocus(focus);
            }
        }
    }
}

impl Drop for Form {
    fn drop(&mut self) {
        let handle = self.window as isize;
        DIALOGS.with(|dialogs| dialogs.borrow_mut().retain(|open| *open != handle));
        // SAFETY: the window (with its controls) and the font are ours and destroyed once; the
        // controls are gone before the font.
        unsafe {
            SetWindowLongPtrW(self.window, GWLP_USERDATA, 0);
            DestroyWindow(self.window);
            DeleteObject(self.font);
        }
    }
}

/// Moves `control` to `x`, `y` with `width` × `height` (pixels).
pub fn place(control: HWND, x: i32, y: i32, width: i32, height: i32) {
    // SAFETY: plain call on our control.
    unsafe { MoveWindow(control, x, y, width, height, 1) };
}

/// Sets a control's text (line breaks as Windows draws them).
pub fn set_text(control: HWND, text: &str) {
    let text = wide(&crlf(text));
    // SAFETY: `text` is NUL-terminated.
    unsafe { SetWindowTextW(control, text.as_ptr()) };
}

/// A control's text.
pub fn text(control: HWND) -> String {
    // SAFETY: the buffer holds the length plus the NUL.
    unsafe {
        let length = GetWindowTextLengthW(control).max(0);
        let mut buffer = vec![0u16; length as usize + 1];
        let written = GetWindowTextW(control, buffer.as_mut_ptr(), length + 1).max(0);
        from_wide(&buffer[..written as usize])
    }
}

/// Lets `control` be used or greys it.
pub fn enable(control: HWND, enabled: bool) {
    // SAFETY: plain call.
    unsafe { EnableWindow(control, i32::from(enabled)) };
}

/// Shows or hides `control`.
pub fn show(control: HWND, shown: bool) {
    // SAFETY: plain call.
    unsafe { ShowWindow(control, if shown { SW_SHOW } else { SW_HIDE }) };
}

/// Whether a check box is ticked.
pub fn is_checked(control: HWND) -> bool {
    // SAFETY: plain message.
    (unsafe { SendMessageW(control, BM_GETCHECK, 0, 0) }) as usize == BST_CHECKED
}

/// Ticks or clears a check box.
pub fn set_checked(control: HWND, checked: bool) {
    // SAFETY: plain message.
    unsafe { SendMessageW(control, BM_SETCHECK, usize::from(checked), 0) };
}

/// Lists `rows` (or `empty` as the only line) and selects `selected`.
pub fn fill_list(list: HWND, rows: &[String], empty: &str, selected: Option<usize>) {
    // SAFETY: the strings are NUL-terminated and copied by the list box.
    unsafe {
        SendMessageW(list, LB_RESETCONTENT, 0, 0);
        if rows.is_empty() {
            let line = wide(empty);
            SendMessageW(list, LB_ADDSTRING, 0, line.as_ptr() as isize);
            return;
        }
        for row in rows {
            let line = wide(row);
            SendMessageW(list, LB_ADDSTRING, 0, line.as_ptr() as isize);
        }
        if let Some(row) = selected {
            SendMessageW(list, LB_SETCURSEL, row, 0);
        }
    }
}

/// The selected row of a list.
pub fn selection(list: HWND) -> Option<usize> {
    // SAFETY: plain message; LB_ERR (-1) means none.
    let row = unsafe { SendMessageW(list, LB_GETCURSEL, 0, 0) };
    usize::try_from(row).ok()
}
