//! The tray icon and its menu.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Shell::{NOTIFYICONDATAW, Shell_NotifyIconW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, LoadIconW, PostMessageW, SetForegroundWindow,
    TrackPopupMenu,
};

use super::consts::{
    IDI_APPLICATION, MF_SEPARATOR, MF_STRING, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP,
};
use super::system::cursor;
use crate::strings::Strings;
use crate::text::wide;

/// The message the tray icon sends to the app window.
pub const CALLBACK: u32 = WM_APP + 1;
const ICON_ID: u32 = 1;
/// `WM_NULL`: sent after the menu so it closes properly.
const WM_NULL: u32 = 0;

/// What the tray menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Open = 1,
    Pause15,
    Pause60,
    PauseOpen,
    Resume,
    SkipNext,
    Clear,
    Quit,
}

const ITEMS: [MenuItem; 8] = [
    MenuItem::Open,
    MenuItem::Pause15,
    MenuItem::Pause60,
    MenuItem::PauseOpen,
    MenuItem::Resume,
    MenuItem::SkipNext,
    MenuItem::Clear,
    MenuItem::Quit,
];

fn notify_data(window: HWND, tip: &str) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ICON_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: CALLBACK,
        ..NOTIFYICONDATAW::default()
    };
    // SAFETY: a null instance with a predefined id loads a system icon.
    data.hIcon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION as *const u16) };
    for (slot, unit) in data.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
        *slot = unit;
    }
    data
}

/// Shows the tray icon; false when the shell refused (no taskbar yet).
pub fn add(window: HWND, tip: &str) -> bool {
    let data = notify_data(window, tip);
    // SAFETY: `data` is fully initialised with its size set.
    unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data) != 0 }
}

pub fn remove(window: HWND) {
    let data = notify_data(window, "");
    // SAFETY: as above.
    unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const data) };
}

/// Shows the menu at the pointer and returns the chosen item. Pausing shows only Resume while
/// paused, and the pause choices otherwise.
pub fn choose(window: HWND, strings: &Strings, paused: bool) -> Option<MenuItem> {
    let label = |item: MenuItem| match item {
        MenuItem::Open => strings.open_history,
        MenuItem::Pause15 => strings.pause_15,
        MenuItem::Pause60 => strings.pause_60,
        MenuItem::PauseOpen => strings.pause_open,
        MenuItem::Resume => strings.resume,
        MenuItem::SkipNext => strings.skip_next,
        MenuItem::Clear => strings.clear_history,
        MenuItem::Quit => strings.quit,
    };
    let shown = |item: MenuItem| match item {
        MenuItem::Pause15 | MenuItem::Pause60 | MenuItem::PauseOpen => !paused,
        MenuItem::Resume => paused,
        _ => true,
    };
    // SAFETY: the menu is created, shown modally, and destroyed here; labels live for each call.
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        for item in ITEMS.into_iter().filter(|item| shown(*item)) {
            if matches!(item, MenuItem::SkipNext | MenuItem::Quit) {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
            }
            let text = wide(label(item));
            AppendMenuW(menu, MF_STRING, item as usize, text.as_ptr());
        }
        let point = cursor();
        // The menu closes when clicking elsewhere only if the window is in front.
        SetForegroundWindow(window);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            window,
            null(),
        );
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);
        chosen
    };
    ITEMS.into_iter().find(|item| *item as i32 == chosen)
}
