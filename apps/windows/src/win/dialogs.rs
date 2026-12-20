//! The standard Save and Open dialogs, and the local time for file names.

use std::ptr::null;

use windows_sys::Win32::Foundation::{HWND, SYSTEMTIME};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

use crate::saving::{LocalTime, filter};
use crate::text::{from_wide, wide};

/// Room for a long path, in UTF-16 units.
const PATH_UNITS: usize = 32_768;

/// The time on this PC's clock.
pub fn local_time() -> LocalTime {
    let mut now = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    // SAFETY: `now` is a valid out pointer.
    unsafe { GetLocalTime(&raw mut now) };
    LocalTime {
        year: now.wYear,
        month: now.wMonth,
        day: now.wDay,
        hour: now.wHour,
        minute: now.wMinute,
        second: now.wSecond,
    }
}

/// Asks where to save a file named `name` of type (`label`, `pattern`); `None` when cancelled.
pub fn save_path(
    owner: HWND,
    name: &str,
    label: &str,
    pattern: &str,
    extension: &str,
) -> Option<String> {
    ask(owner, name, label, pattern, extension, true)
}

/// Asks for a file of type (`label`, `pattern`) to open; `None` when cancelled.
pub fn open_path(owner: HWND, label: &str, pattern: &str) -> Option<String> {
    ask(owner, "", label, pattern, "", false)
}

fn ask(
    owner: HWND,
    name: &str,
    label: &str,
    pattern: &str,
    extension: &str,
    save: bool,
) -> Option<String> {
    let types = filter(&[(label, pattern)]);
    let extension = wide(extension);
    let mut path = vec![0u16; PATH_UNITS];
    for (slot, unit) in path
        .iter_mut()
        .zip(name.encode_utf16().take(PATH_UNITS - 1))
    {
        *slot = unit;
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: types.as_ptr(),
        nFilterIndex: 1,
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: PATH_UNITS as u32,
        lpstrDefExt: if save { extension.as_ptr() } else { null() },
        Flags: OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..OPENFILENAMEW::default()
    };
    // SAFETY: every pointer in `dialog` points into buffers alive for the call; the dialog runs
    // its own message loop and returns when closed.
    let chosen = unsafe {
        if save {
            GetSaveFileNameW(&raw mut dialog)
        } else {
            GetOpenFileNameW(&raw mut dialog)
        }
    } != 0;
    chosen.then(|| from_wide(&path))
}
