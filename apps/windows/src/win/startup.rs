//! Starting with Windows, through the current user's `Run` key (no administrator rights).

use std::ptr::{null, null_mut};

use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};

use super::consts::{ERROR_SUCCESS, KEY_READ, KEY_SET_VALUE, REG_SZ};
use crate::startup::{RUN_KEY, VALUE_NAME, command, starts};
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

/// This executable's full path.
fn exe_path() -> Option<String> {
    let mut buffer = vec![0u16; 1024];
    // SAFETY: `buffer` holds its length in units; a null module means this executable.
    let length =
        unsafe { GetModuleFileNameW(null_mut(), buffer.as_mut_ptr(), buffer.len() as u32) };
    (length > 0 && (length as usize) < buffer.len()).then(|| from_wide(&buffer[..length as usize]))
}

/// Whether Windows starts this copy of Supercy at sign-in.
pub fn is_enabled() -> bool {
    let (Some(key), Some(exe)) = (Key::open(KEY_READ), exe_path()) else {
        return false;
    };
    let name = wide(VALUE_NAME);
    let mut buffer = vec![0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: `buffer` holds `size` bytes; `size` is updated to the bytes written.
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
    status == ERROR_SUCCESS && starts(&from_wide(&buffer[..size as usize / 2]), &exe)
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
