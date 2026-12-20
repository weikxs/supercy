use super::super::consts::WM_APP;
use super::super::consts::WM_KEYDOWN;
use super::super::consts::WM_SETFONT;
use super::super::consts::WS_CHILD;
use super::super::consts::WS_VISIBLE;
use super::super::system::held_keys;
use super::super::system::instance;
use super::super::system::message;
use super::{BASE_DPI, DEFAULT_GUI_FONT, Editor, TextBox, dpi};
use crate::annotate::TEXT_SIZE;
use crate::input::vk;
use crate::text::wide;
use cy_ffi::AnnotationCommand;
use cy_ffi::AnnotationPoint;
use cy_ffi::AnnotationShapeKind;
use std::cell::RefCell;
use std::ptr::null;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::LRESULT;
use windows_sys::Win32::Foundation::WPARAM;
use windows_sys::Win32::Graphics::Gdi::GetStockObject;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::Shell::DefSubclassProc;
use windows_sys::Win32::UI::Shell::RemoveWindowSubclass;
use windows_sys::Win32::UI::Shell::SetWindowSubclass;
use windows_sys::Win32::UI::WindowsAndMessaging::CreateWindowExW;
use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextLengthW;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

/// Sent to the editor by its text box: `wparam` is [`TEXT_KEEP`] or [`TEXT_DROP`].
pub(super) const WM_TEXT_DONE: u32 = WM_APP + 20;

pub(super) const TEXT_KEEP: usize = 1;

pub(super) const TEXT_DROP: usize = 0;

pub(super) const TEXT_BOX_ID: usize = 1;

pub(super) const WM_KILLFOCUS: u32 = 0x0008;

pub(super) const ES_MULTILINE: u32 = 0x0004;

pub(super) const ES_AUTOVSCROLL: u32 = 0x0040;

pub(super) const ES_AUTOHSCROLL: u32 = 0x0080;

pub(super) const WS_BORDER: u32 = 0x0080_0000;

/// The text box's size at 100 %, before it is scaled.
pub(super) const TEXT_BOX: (i32, i32) = (260, 72);

/// Opens a text box at window point `at` for text starting at image point `origin`.
pub(super) fn open_text_box(
    editor: &mut Editor,
    window: HWND,
    at: (i32, i32),
    origin: AnnotationPoint,
) {
    let scale = |size: i32| size * dpi(window) / BASE_DPI;
    let (class, empty) = (wide("EDIT"), wide(""));
    // SAFETY: both strings are NUL-terminated; the control is a child of our window and its
    // subclass is removed before it is destroyed.
    let control = unsafe {
        let control = CreateWindowExW(
            0,
            class.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_BORDER | ES_MULTILINE | ES_AUTOVSCROLL | ES_AUTOHSCROLL,
            at.0,
            at.1,
            scale(TEXT_BOX.0),
            scale(TEXT_BOX.1),
            window,
            TEXT_BOX_ID as *mut core::ffi::c_void,
            instance(),
            null(),
        );
        if control.is_null() {
            return;
        }
        SendMessageW(
            control,
            WM_SETFONT,
            GetStockObject(DEFAULT_GUI_FONT) as usize,
            1,
        );
        SetWindowSubclass(control, Some(text_box_proc), TEXT_BOX_ID, window as usize);
        SetFocus(control);
        control
    };
    editor.text_box = Some(TextBox { control, origin });
}

/// The text box's keys: Ctrl+Enter keeps the text, Esc drops it; leaving the box keeps it.
/// The editor is told by a posted message, as the box cannot close itself while it runs.
pub(super) unsafe extern "system" fn text_box_proc(
    control: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    editor: usize,
) -> LRESULT {
    let tell = |result: usize| {
        // SAFETY: the editor window owns this control.
        unsafe { PostMessageW(editor as HWND, WM_TEXT_DONE, result, 0) };
    };
    match message {
        WM_KEYDOWN if wparam as u32 == vk::ESCAPE => {
            tell(TEXT_DROP);
            return 0;
        }
        WM_KEYDOWN if wparam as u32 == vk::RETURN && held_keys().ctrl => {
            tell(TEXT_KEEP);
            return 0;
        }
        WM_KILLFOCUS => tell(TEXT_KEEP),
        _ => {}
    }
    // SAFETY: the default handling of the edit control.
    unsafe { DefSubclassProc(control, message, wparam, lparam) }
}

/// Adds the typed text as a text shape and closes the box.
pub(super) fn commit_text(cell: &RefCell<Editor>, window: HWND) {
    let Ok(mut editor) = cell.try_borrow_mut() else {
        return;
    };
    let Some(text_box) = editor.text_box.take() else {
        return;
    };
    let text = read_text(text_box.control).replace("\r\n", "\n");
    destroy_text_box(text_box.control);
    if !text.trim().is_empty() {
        let kind = AnnotationShapeKind::Text {
            origin: text_box.origin,
            text,
            font_size: TEXT_SIZE,
        };
        let style = editor.palette.style();
        editor.change(AnnotationCommand::Add { kind, style });
    }
    // SAFETY: plain call on our window.
    unsafe { SetFocus(window) };
}

/// Closes the box without keeping its text.
pub(super) fn drop_text(cell: &RefCell<Editor>) {
    if let Ok(mut editor) = cell.try_borrow_mut()
        && let Some(text_box) = editor.text_box.take()
    {
        destroy_text_box(text_box.control);
    }
}

pub(super) fn destroy_text_box(control: HWND) {
    // SAFETY: our own child control, unsubclassed and destroyed once.
    unsafe {
        RemoveWindowSubclass(control, Some(text_box_proc), TEXT_BOX_ID);
        DestroyWindow(control);
    }
}

pub(super) fn read_text(control: HWND) -> String {
    // SAFETY: the buffer holds the length plus the NUL.
    unsafe {
        let length = GetWindowTextLengthW(control).max(0);
        let mut buffer = vec![0u16; length as usize + 1];
        let written = GetWindowTextW(control, buffer.as_mut_ptr(), length + 1).max(0);
        String::from_utf16_lossy(&buffer[..written as usize])
    }
}
