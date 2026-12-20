//! Reading and writing the clipboard. Only the formats the core uses are read (reading a format
//! can make the source app render it); the rest is listed by name.

use std::ptr::null_mut;
use std::thread::sleep;
use std::time::Duration;

use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardFormatNameW, GetClipboardOwner, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::UI::Shell::DragQueryFileW;

use super::consts::GMEM_MOVEABLE;
use crate::paste::{Output, Target};
use crate::snapshot::{Content, Format, cf, recording_forbidden};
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

/// The window that last wrote the clipboard, to tell Supercy's own writes from copies made by
/// others (checked when the change arrives, so a later write by another app is never mistaken).
pub fn owner() -> HWND {
    // SAFETY: no arguments.
    unsafe { GetClipboardOwner() }
}

/// Every format on the clipboard, with the data of those the core uses; `None` when the clipboard
/// could not be opened. The "do not record" markers are read first: when they forbid recording,
/// nothing else is read (a password never reaches this process's memory). Of the bitmap formats,
/// which Windows offers as copies of each other, only the first is read.
pub fn read(owner: HWND) -> Option<Vec<(Format, Content)>> {
    let _open = Open::new(owner)?;
    let mut listed = Vec::new();
    let mut id = 0;
    loop {
        // SAFETY: the clipboard is open; 0 starts the list, 0 ends it.
        id = unsafe { EnumClipboardFormats(id) };
        if id == 0 {
            break;
        }
        listed.push(Format {
            id,
            name: format_name(id),
        });
    }
    let markers: Vec<(Format, Content)> = listed
        .iter()
        .filter(|format| format.is_marker())
        .map(|format| (format.clone(), content_of(format)))
        .collect();
    let forbidden = recording_forbidden(&markers);
    let mut bitmap_read = false;
    let formats = listed
        .into_iter()
        .map(|format| {
            if let Some((_, content)) = markers.iter().find(|(marker, _)| *marker == format) {
                return (format, content.clone());
            }
            let wanted = !forbidden && format.is_read() && !(format.is_bitmap() && bitmap_read);
            bitmap_read |= wanted && format.is_bitmap();
            let content = if wanted {
                content_of(&format)
            } else {
                Content::Unread
            };
            (format, content)
        })
        .collect();
    Some(formats)
}

/// The registered name of a format; `None` for standard ones.
fn format_name(id: u32) -> Option<String> {
    let mut buffer = [0u16; 256];
    // SAFETY: `buffer` holds 256 units.
    let length = unsafe { GetClipboardFormatNameW(id, buffer.as_mut_ptr(), buffer.len() as i32) };
    (length > 0).then(|| from_wide(&buffer[..length as usize]))
}

fn content_of(format: &Format) -> Content {
    let id = format.id;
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
    if size > format.read_limit() {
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
