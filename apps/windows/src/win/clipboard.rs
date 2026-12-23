//! Reading and writing the clipboard. Only the formats the core uses are read (reading a format
//! can make the source app render it); the rest is listed by name.

use std::ptr::null_mut;
use std::thread::sleep;
use std::time::Duration;

use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardFormatNameW, GetClipboardOwner, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};

use super::consts::GMEM_MOVEABLE;
use crate::files;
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

/// The clipboard's sequence number, which changes with every write; read after one of
/// Supercy's own writes, it tells that write's change apart from any other.
pub fn sequence() -> u32 {
    // SAFETY: no arguments.
    unsafe { GetClipboardSequenceNumber() }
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
    // SAFETY: clipboard data is global memory; its size is read before it is locked.
    let size = unsafe { GlobalSize(handle) };
    if size > format.read_limit() {
        return Content::TooLarge(u64::try_from(size).unwrap_or(u64::MAX));
    }
    let Some(bytes) = locked_bytes(handle, size) else {
        return Content::Unread;
    };
    if id == cf::HDROP {
        // Another app wrote this list: it is parsed from the copied bytes, within their bounds.
        return Content::Files(files::paths_of_drop_files(&bytes, ansi_text));
    }
    Content::Data(bytes)
}

/// A copy of the `size` bytes of global memory `handle`.
fn locked_bytes(handle: HANDLE, size: usize) -> Option<Vec<u8>> {
    // SAFETY: the lock gives `size` readable bytes (its `GlobalSize`) until the unlock below.
    unsafe {
        let data = GlobalLock(handle);
        if data.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(data.cast::<u8>(), size).to_vec();
        GlobalUnlock(handle);
        Some(bytes)
    }
}

/// 8-bit text in the system code page, as old apps write file names.
fn ansi_text(bytes: &[u8]) -> String {
    let Ok(length) = i32::try_from(bytes.len()) else {
        return String::new();
    };
    if length == 0 {
        return String::new();
    }
    // SAFETY: `bytes` holds `length` bytes; a null buffer asks for the length in units.
    let units = unsafe { MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), length, null_mut(), 0) };
    let Ok(capacity) = usize::try_from(units) else {
        return String::new();
    };
    let mut buffer = vec![0u16; capacity];
    // SAFETY: `buffer` holds `units` units.
    let written = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            0,
            bytes.as_ptr(),
            length,
            buffer.as_mut_ptr(),
            units,
        )
    };
    let written = usize::try_from(written).unwrap_or(0).min(buffer.len());
    String::from_utf16_lossy(&buffer[..written])
}

/// Replaces the clipboard with `outputs`; false when it could not be opened or nothing was set.
/// Every format's memory is prepared before the clipboard is emptied, so a failure leaves what
/// the user had copied in place.
pub fn write(owner: HWND, outputs: &[Output]) -> bool {
    let prepared: Vec<(u32, Global)> = outputs
        .iter()
        .filter_map(|output| {
            let format = format_id(&output.target);
            if format == 0 {
                return None;
            }
            Some((format, Global::filled(&output.data)?))
        })
        .collect();
    if prepared.is_empty() {
        return false;
    }
    let Some(_open) = Open::new(owner) else {
        return false;
    };
    // SAFETY: the clipboard is open and owned by `owner` after this.
    if unsafe { EmptyClipboard() } == 0 {
        return false;
    }
    let mut written = false;
    for (format, memory) in prepared {
        written |= memory.hand_to_clipboard(format);
    }
    written
}

fn format_id(target: &Target) -> u32 {
    match *target {
        Target::Standard(id) => id,
        Target::Registered(name) => {
            let name = wide(name);
            // SAFETY: `name` is NUL-terminated; registering an existing name returns its id.
            unsafe { RegisterClipboardFormatW(name.as_ptr()) }
        }
    }
}

/// Global memory for the clipboard, freed when dropped unless the clipboard took it.
struct Global(HGLOBAL);

impl Global {
    fn filled(data: &[u8]) -> Option<Self> {
        // SAFETY: the memory is allocated and filled while locked; `Self` frees it on failure.
        unsafe {
            let memory = Self(GlobalAlloc(GMEM_MOVEABLE, data.len().max(1)));
            if memory.0.is_null() {
                return None;
            }
            let target = GlobalLock(memory.0);
            if target.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), target.cast::<u8>(), data.len());
            GlobalUnlock(memory.0);
            Some(memory)
        }
    }

    /// Hands the memory to the open clipboard, which owns it once this succeeds.
    fn hand_to_clipboard(self, format: u32) -> bool {
        // SAFETY: the clipboard is open; on success it owns the memory, so it is not freed.
        let taken = unsafe { !SetClipboardData(format, self.0).is_null() };
        if taken {
            std::mem::forget(self);
        }
        taken
    }
}

impl Drop for Global {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the memory was allocated by `filled` and nobody else owns it.
            unsafe { GlobalFree(self.0) };
        }
    }
}
