//! Starting with Windows, through the current user's `Run` key (no administrator rights).

use std::ptr::{null, null_mut};

use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};

use super::consts::{ERROR_SUCCESS, KEY_READ, KEY_SET_VALUE, REG_SZ};
use crate::startup::{MAX_PATH_UNITS, RUN_KEY, VALUE_NAME, command, path_buffer_sizes, starts};
use crate::text::{from_wide, wide};

/// The `Run` key, open until dropped.
struct Key(HKEY);

impl Key {
    fn open(access: u32) -> Option<Self> {
        let path = wide(RUN_KEY);
        let mut key: HKEY = null_mut();
        // SAFETY: `path` is NUL-terminated and `key` a valid out pointer.
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, access, &raw mut key) };
        (status == ERROR_SUCCESS).then_some(Self(key))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by `open` and is closed once.
        unsafe { RegCloseKey(self.0) };
    }
}

/// This executable's full path, however long; `None` when Windows does not give it.
fn exe_path() -> Option<String> {
    for capacity in path_buffer_sizes() {
        let mut buffer = vec![0u16; capacity];
        // SAFETY: `buffer` holds `capacity` units; a null module means this executable. A path
        // that does not fit is cut to `capacity` units, so a larger buffer is tried.
        let units = capacity as u32;
        let length = unsafe { GetModuleFileNameW(null_mut(), buffer.as_mut_ptr(), units) } as usize;
        if length == 0 {
            return None;
        }
        if length < capacity {
            return Some(from_wide(&buffer[..length]));
        }
    }
    None
}

/// Whether Windows starts this copy of Supercy at sign-in.
pub fn is_enabled() -> bool {
    let (Some(key), Some(exe)) = (Key::open(KEY_READ), exe_path()) else {
        return false;
    };
    let name = wide(VALUE_NAME);
    let mut size = 0u32;
    // SAFETY: a null buffer asks for the value's size in bytes.
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            name.as_ptr(),
            null(),
            null_mut(),
            null_mut(),
            &raw mut size,
        )
    };
    // The stored command is the path in quotes: anything longer is not Supercy's.
    let longest = (MAX_PATH_UNITS + 3) * 2;
    if status != ERROR_SUCCESS || size == 0 || size as usize > longest {
        return false;
    }
    let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
    // SAFETY: `buffer` holds at least `size` bytes; `size` is updated to the bytes written.
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            name.as_ptr(),
            null(),
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    let written = (size as usize / 2).min(buffer.len());
    status == ERROR_SUCCESS && starts(&from_wide(&buffer[..written]), &exe)
}

/// Turns starting with Windows on or off; false when the registry refused.
pub fn set(enabled: bool) -> bool {
    let Some(key) = Key::open(KEY_SET_VALUE) else {
        return false;
    };
    let name = wide(VALUE_NAME);
    if !enabled {
        // SAFETY: `name` is NUL-terminated.
        let status = unsafe { RegDeleteValueW(key.0, name.as_ptr()) };
        return status == ERROR_SUCCESS || status == super::consts::ERROR_FILE_NOT_FOUND;
    }
    let Some(exe) = exe_path() else { return false };
    let value = wide(&command(&exe));
    // SAFETY: `value` is a NUL-terminated wide string of the given size in bytes.
    let status = unsafe {
        RegSetValueExW(
            key.0,
            name.as_ptr(),
            0,
            REG_SZ,
            value.as_ptr().cast(),
            (value.len() * 2) as u32,
        )
    };
    status == ERROR_SUCCESS
}
