//! Sync's Windows side: the devices and pairing windows, the network watch, and waking the
//! window thread when sync or a pairing reports something.

pub mod controls;
pub mod devices;
pub mod networks;
pub mod pairing;

use std::sync::Arc;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::sync::notes::Inbox;
use crate::text::from_wide;
use crate::win::consts::WM_SYNC_NOTE;

/// Longest computer name read, in UTF-16 units.
const NAME_UNITS: usize = 256;

/// An inbox whose notes wake `window` with `WM_SYNC_NOTE` (posted from the core's threads; the
/// window thread then takes the notes).
pub fn inbox(window: HWND) -> Arc<Inbox> {
    let target = window as isize;
    Inbox::new(Box::new(move || {
        // SAFETY: posting a plain message; a window that is gone only makes the call fail.
        unsafe { PostMessageW(target as HWND, WM_SYNC_NOTE, 0, 0) };
    }))
}

/// The computer's name, to suggest as this PC's device name; empty when Windows gives none.
pub fn computer_name() -> String {
    let mut buffer = [0u16; NAME_UNITS];
    let mut size = NAME_UNITS as u32;
    // SAFETY: `buffer` holds `size` units; `size` is updated to the length written.
    let read =
        unsafe { GetComputerNameExW(ComputerNameDnsHostname, buffer.as_mut_ptr(), &raw mut size) }
            != 0;
    if read {
        from_wide(&buffer[..(size as usize).min(NAME_UNITS)])
    } else {
        String::new()
    }
}
