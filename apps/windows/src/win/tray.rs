//! The tray icon and its menu.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Shell::{NOTIFYICONDATAW, Shell_NotifyIconW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, DestroyIcon, DestroyMenu,
    GetSystemMetrics, HICON, HMENU, LoadIconW, PostMessageW, SetForegroundWindow, TrackPopupMenu,
};

use super::consts::{
    ICON_VERSION, IDI_APPLICATION, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, SM_CXSMICON, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_TRAY_CALLBACK,
};
use super::system::cursor;
use cy_ffi::Settings;

use crate::input::HotKey;
use crate::preferences::{ALL, Preference};
use crate::strings::Strings;
use crate::sync::menu::{
    SYNC_ITEMS, SyncItem, SyncMenuState, entries, key_problem_line, label, status_line,
};
use crate::text::wide;

/// The message the tray icon sends to the app window.
pub const CALLBACK: u32 = WM_TRAY_CALLBACK;
const ICON_ID: u32 = 1;
/// `WM_NULL`: sent after the menu so it closes properly.
const WM_NULL: u32 = 0;

/// What the tray menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Open = 1,
    Capture,
    Pause15,
    Pause60,
    PauseOpen,
    Resume,
    SkipNext,
    Clear,
    StartWithWindows,
    ExportPins,
    ImportPins,
    Quit,
}

const ITEMS: [MenuItem; 12] = [
    MenuItem::Open,
    MenuItem::Capture,
    MenuItem::Pause15,
    MenuItem::Pause60,
    MenuItem::PauseOpen,
    MenuItem::Resume,
    MenuItem::SkipNext,
    MenuItem::Clear,
    MenuItem::StartWithWindows,
    MenuItem::ExportPins,
    MenuItem::ImportPins,
    MenuItem::Quit,
];

/// Copies `text` into a fixed field, cut to leave room for the NUL.
fn copy_into(field: &mut [u16], text: &str) {
    let room = field.len().saturating_sub(1);
    for (slot, unit) in field.iter_mut().zip(text.encode_utf16().take(room)) {
        *slot = unit;
    }
}

fn notify_data(window: HWND, tip: &str, icon: HICON) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ICON_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: CALLBACK,
        hIcon: icon,
        ..NOTIFYICONDATAW::default()
    };
    copy_into(&mut data.szTip, tip);
    data
}

/// Changes the tray icon's tooltip.
pub fn set_tip(window: HWND, tip: &str) {
    let mut data = notify_data(window, tip, null_mut());
    data.uFlags = NIF_TIP;
    // SAFETY: `data` is fully initialised with its size set.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) };
}

/// Shows a notice from the tray icon; clicking it sends `NIN_BALLOONUSERCLICK` to the window.
pub fn notice(window: HWND, title: &str, text: &str, warning: bool) {
    let mut data = notify_data(window, "", null_mut());
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
    copy_into(&mut data.szInfoTitle, title);
    copy_into(&mut data.szInfo, text);
    // SAFETY: `data` is fully initialised with its size set.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) };
}

/// Supercy's icon at the tray's size, or the system's application icon when it cannot be made.
/// The caller destroys it with [`destroy_icon`] once the tray icon is gone.
pub fn app_icon() -> HICON {
    let png = include_bytes!("../../assets/supercy.png");
    // SAFETY: plain call; the PNG bytes live for the call, and a null result is checked.
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON);
        let icon = CreateIconFromResourceEx(
            png.as_ptr(),
            png.len() as u32,
            1,
            ICON_VERSION,
            size,
            size,
            0,
        );
        if icon.is_null() {
            LoadIconW(null_mut(), IDI_APPLICATION as *const u16)
        } else {
            icon
        }
    }
}

pub fn destroy_icon(icon: HICON) {
    // SAFETY: an icon from `app_icon`; destroying the shared system icon instead does nothing.
    unsafe { DestroyIcon(icon) };
}

/// Shows the tray icon; false when the shell refused (no taskbar yet).
pub fn add(window: HWND, tip: &str, icon: HICON) -> bool {
    let data = notify_data(window, tip, icon);
    // SAFETY: `data` is fully initialised with its size set.
    unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data) != 0 }
}

pub fn remove(window: HWND) {
    let data = notify_data(window, "", null_mut());
    // SAFETY: as above.
    unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const data) };
}

/// What the menu shows ticked or hidden.
pub struct MenuState {
    /// Recording is paused: only Resume is offered, not the pause choices.
    pub paused: bool,
    /// Windows starts Supercy at sign-in.
    pub starts_with_windows: bool,
    /// The settings, for the Settings submenu (left out when they cannot be read).
    pub settings: Option<Settings>,
    /// The history shortcut registered now, ticked in the Settings submenu.
    pub history_shortcut: Option<HotKey>,
    /// Sync, for the Sync submenu (left out when its state cannot be read).
    pub sync: Option<SyncMenuState>,
}

/// What was chosen in the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// A command of the main menu.
    Item(MenuItem),
    /// An entry of the Settings submenu.
    Preference(Preference),
    /// The ignored app at this place in the list: record its copies again.
    RecordAgain(usize),
    /// An entry of the Sync submenu.
    Sync(SyncItem),
}

/// Ids of the Settings submenu's entries start here, after the main menu's.
const PREFERENCE_BASE: usize = 100;
/// Ids of the Sync submenu's entries start here, after the settings'.
const SYNC_BASE: usize = 200;
/// Ids of the ignored apps start here, after the Sync submenu's.
const IGNORED_BASE: usize = 1_000;

/// Shows the menu at the pointer and returns what was chosen.
pub fn choose(window: HWND, strings: &Strings, state: &MenuState) -> Option<Chosen> {
    let label = |item: MenuItem| match item {
        MenuItem::Open => strings.open_history,
        MenuItem::Capture => strings.take_screenshot,
        MenuItem::Pause15 => strings.pause_15,
        MenuItem::Pause60 => strings.pause_60,
        MenuItem::PauseOpen => strings.pause_open,
        MenuItem::Resume => strings.resume,
        MenuItem::SkipNext => strings.skip_next,
        MenuItem::Clear => strings.clear_history,
        MenuItem::StartWithWindows => strings.start_with_windows,
        MenuItem::ExportPins => strings.export_pins,
        MenuItem::ImportPins => strings.import_pins,
        MenuItem::Quit => strings.quit,
    };
    let shown = |item: MenuItem| match item {
        MenuItem::Pause15 | MenuItem::Pause60 | MenuItem::PauseOpen => !state.paused,
        MenuItem::Resume => state.paused,
        _ => true,
    };
    let tick = |on: bool| if on { MF_CHECKED } else { 0 };
    // SAFETY: the menus are created, shown modally, and destroyed here (the submenu with its
    // parent); labels live for each call.
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        for item in ITEMS.into_iter().filter(|item| shown(*item)) {
            if matches!(
                item,
                MenuItem::SkipNext | MenuItem::StartWithWindows | MenuItem::ExportPins
            ) {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
            }
            if item == MenuItem::Quit {
                append_sync(menu, strings, state.sync.as_ref());
                append_settings(
                    menu,
                    strings,
                    state.settings.as_ref(),
                    state.history_shortcut,
                );
            }
            let text = wide(label(item));
            let checked = item == MenuItem::StartWithWindows && state.starts_with_windows;
            AppendMenuW(
                menu,
                MF_STRING | tick(checked),
                item as usize,
                text.as_ptr(),
            );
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
    let chosen = usize::try_from(chosen).ok()?;
    if let Some(index) = chosen.checked_sub(IGNORED_BASE) {
        return Some(Chosen::RecordAgain(index));
    }
    if let Some(item) = chosen
        .checked_sub(SYNC_BASE)
        .and_then(|index| SYNC_ITEMS.get(index))
    {
        return Some(Chosen::Sync(*item));
    }
    if let Some(index) = chosen.checked_sub(PREFERENCE_BASE) {
        return ALL.get(index).copied().map(Chosen::Preference);
    }
    ITEMS
        .into_iter()
        .find(|item| *item as usize == chosen)
        .map(Chosen::Item)
}

/// Adds the Sync submenu to `menu`: sync's state, then what can be done now (the rest grey).
fn append_sync(menu: HMENU, strings: &Strings, state: Option<&SyncMenuState>) {
    let Some(state) = state else { return };
    let sync = &strings.sync;
    // SAFETY: the submenu is handed to `menu`, which destroys it; labels live for each call.
    unsafe {
        let submenu = CreatePopupMenu();
        if submenu.is_null() {
            return;
        }
        let status = wide(&status_line(state.status, sync));
        AppendMenuW(submenu, MF_STRING | MF_GRAYED, 0, status.as_ptr());
        if let Some(problem) = state.key_problem {
            let line = wide(key_problem_line(problem, sync));
            AppendMenuW(submenu, MF_STRING | MF_GRAYED, 0, line.as_ptr());
        }
        for entry in entries(state) {
            if entry.separated || entry.item == SYNC_ITEMS[0] {
                AppendMenuW(submenu, MF_SEPARATOR, 0, null());
            }
            let text = wide(label(entry.item, sync));
            let mut flags = MF_STRING;
            if entry.checked {
                flags |= MF_CHECKED;
            }
            if !entry.enabled {
                flags |= MF_GRAYED;
            }
            let index = SYNC_ITEMS
                .iter()
                .position(|item| *item == entry.item)
                .unwrap_or(0);
            AppendMenuW(submenu, flags, SYNC_BASE + index, text.as_ptr());
        }
        let title = wide(sync.menu);
        AppendMenuW(menu, MF_POPUP, submenu as usize, title.as_ptr());
    }
}

/// Adds the Settings submenu to `menu`, with the current choices ticked (for the shortcut, the
/// one registered now).
fn append_settings(
    menu: HMENU,
    strings: &Strings,
    settings: Option<&Settings>,
    shortcut: Option<HotKey>,
) {
    let Some(settings) = settings else { return };
    // SAFETY: the submenu is handed to `menu`, which destroys it; labels live for each call.
    unsafe {
        let submenu = CreatePopupMenu();
        if submenu.is_null() {
            return;
        }
        for (index, preference) in ALL.into_iter().enumerate() {
            if preference.starts_group() {
                AppendMenuW(submenu, MF_SEPARATOR, 0, null());
            }
            let text = wide(&preference.label(strings));
            let flags = MF_STRING
                | if preference.is_ticked(settings, shortcut) {
                    MF_CHECKED
                } else {
                    0
                };
            AppendMenuW(submenu, flags, PREFERENCE_BASE + index, text.as_ptr());
        }
        append_ignored(submenu, strings, &settings.ignored_apps);
        let title = wide(strings.settings);
        AppendMenuW(menu, MF_POPUP, submenu as usize, title.as_ptr());
    }
}

/// Adds the ignored apps, each ticked; choosing one records its copies again.
fn append_ignored(menu: HMENU, strings: &Strings, apps: &[String]) {
    if apps.is_empty() {
        return;
    }
    // SAFETY: the submenu is handed to `menu`, which destroys it; labels live for each call.
    unsafe {
        let submenu = CreatePopupMenu();
        if submenu.is_null() {
            return;
        }
        for (index, app) in apps.iter().enumerate() {
            let text = wide(app);
            AppendMenuW(
                submenu,
                MF_STRING | MF_CHECKED,
                IGNORED_BASE + index,
                text.as_ptr(),
            );
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        let title = wide(strings.ignored_apps);
        AppendMenuW(menu, MF_POPUP, submenu as usize, title.as_ptr());
    }
}
