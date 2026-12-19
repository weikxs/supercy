//! Reading and writing the clipboard. Only the formats the core uses are read (reading a format
//! can make the source app render it); the rest is listed by name.

use std::ptr::null_mut;
use std::thread::sleep;
use std::time::Duration;

use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardFormatNameW, GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::UI::Shell::DragQueryFileW;

use super::consts::GMEM_MOVEABLE;
use crate::paste::{Output, Target};
use crate::snapshot::{Content, Format, MAX_ENTRY_BYTES, cf};
use crate::text::{from_wide, wide};

/// Another app may hold the clipboard for a moment; it is asked again this often.
const OPEN_ATTEMPTS: u32 = 5;
const OPEN_RETRY: Duration = Duration::from_millis(20);

/// The clipboard, open until dropped.
struct Open;

impl Open {
    fn new(owner: HWND) -> Option<Self> {
        for _ in 0..OPEN_ATTEMPTS {
            // SAFETY: plain call; closed in `drop`.
            if unsafe { OpenClipboard(owner) } != 0 {
                return Some(Self);
            }
            sleep(OPEN_RETRY);
        }
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: the clipboard was opened by `new`.
        unsafe { CloseClipboard() };
    }
}

/// The clipboard's change counter, to tell Supercy's own writes from the user's copies.
pub fn sequence() -> u32 {
    // SAFETY: no arguments.
    unsafe { GetClipboardSequenceNumber() }
}

/// Every format on the clipboard, with the data of those the core uses; `None` when the clipboard
/// could not be opened.
pub fn read(owner: HWND) -> Option<Vec<(Format, Content)>> {
    let _open = Open::new(owner)?;
    let mut formats = Vec::new();
    let mut id = 0;
    loop {
        // SAFETY: the clipboard is open; 0 starts the list, 0 ends it.
        id = unsafe { EnumClipboardFormats(id) };
        if id == 0 {
            break;
        }
        let format = Format {
            id,
            name: format_name(id),
        };
        let content = if format.is_read() {
            content_of(id)
        } else {
            Content::Unread
        };
        formats.push((format, content));
    }
    Some(formats)
}

/// The registered name of a format; `None` for standard ones.
fn format_name(id: u32) -> Option<String> {
    let mut buffer = [0u16; 256];
    // SAFETY: `buffer` holds 256 units.
    let length = unsafe { GetClipboardFormatNameW(id, buffer.as_mut_ptr(), buffer.len() as i32) };
    (length > 0).then(|| from_wide(&buffer[..length as usize]))
}

fn content_of(id: u32) -> Content {
    // SAFETY: the clipboard is open; the handle belongs to it and is not freed here.
    let handle = unsafe { GetClipboardData(id) };
    if handle.is_null() {
        return Content::Unread;
    }
    if id == cf::HDROP {
        return Content::Files(dropped_files(handle));
    }
    // SAFETY: clipboard data is global memory; its size is read before it is locked.
    let size = unsafe { GlobalSize(handle) };
    if size > MAX_ENTRY_BYTES {
        return Content::TooLarge(u64::try_from(size).unwrap_or(u64::MAX));
    }
    // SAFETY: the lock gives `size` readable bytes until the unlock below.
    unsafe {
        let data = GlobalLock(handle);
        if data.is_null() {
            return Content::Unread;
        }
        let bytes = std::slice::from_raw_parts(data.cast::<u8>(), size).to_vec();
        GlobalUnlock(handle);
        Content::Data(bytes)
    }
}

fn dropped_files(handle: HANDLE) -> Vec<String> {
    // SAFETY: `handle` is CF_HDROP data; index 0xFFFFFFFF asks for the count.
    let count = unsafe { DragQueryFileW(handle, u32::MAX, null_mut(), 0) };
    (0..count)
        .filter_map(|index| {
            // SAFETY: a null buffer asks for the length without the NUL.
            let length = unsafe { DragQueryFileW(handle, index, null_mut(), 0) };
            let mut buffer = vec![0u16; length as usize + 1];
            // SAFETY: `buffer` holds `length + 1` units.
            let written = unsafe { DragQueryFileW(handle, index, buffer.as_mut_ptr(), length + 1) };
            (written > 0).then(|| from_wide(&buffer))
        })
        .collect()
}

/// Replaces the clipboard with `outputs`; false when it could not be opened or nothing was set.
pub fn write(owner: HWND, outputs: &[Output]) -> bool {
    let Some(_open) = Open::new(owner) else {
        return false;
    };
    // SAFETY: the clipboard is open and owned by `owner` after this.
    if unsafe { EmptyClipboard() } == 0 {
        return false;
    }
    let mut written = false;
    for output in outputs {
        let format = match output.target {
            Target::Standard(id) => id,
            Target::Registered(name) => {
                let name = wide(name);
                // SAFETY: `name` is NUL-terminated; registering an existing name returns its id.
                unsafe { RegisterClipboardFormatW(name.as_ptr()) }
            }
        };
        if format != 0 && set(format, &output.data) {
            written = true;
        }
    }
    written
}

fn set(format: u32, data: &[u8]) -> bool {
    // SAFETY: the memory is allocated, filled while locked, and either handed to the clipboard
    // (which then owns it) or freed when that fails.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1));
        if memory.is_null() {
            return false;
        }
        let target = GlobalLock(memory);
        if target.is_null() {
            GlobalFree(memory);
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), target.cast::<u8>(), data.len());
        GlobalUnlock(memory);
        if SetClipboardData(format, memory).is_null() {
            GlobalFree(memory);
            return false;
        }
    }
    true
}
