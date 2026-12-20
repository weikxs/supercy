//! Small safe wrappers over single Win32 calls.

use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::{SystemTime, UNIX_EPOCH};

use cy_ffi::SourceApp;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, POINT, RECT};
use windows_sys::Win32::Foundation::{GetLastError, HANDLE};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO, MonitorFromPoint};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, INPUT, INPUT_0, KEYBDINPUT, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetClassNameW, GetCursorPos, GetForegroundWindow,
    GetWindowThreadProcessId, MessageBoxW, PostMessageW, SetForegroundWindow,
};

use super::consts::{
    ERROR_ALREADY_EXISTS, INPUT_KEYBOARD, KEYEVENTF_KEYUP, MONITOR_DEFAULTTONEAREST,
    PROCESS_QUERY_LIMITED_INFORMATION, VK_CONTROL, VK_MENU, VK_SHIFT, WM_OPEN_HISTORY,
};
use crate::input::Held;
use crate::text::{from_wide, wide};

/// Milliseconds since 1970.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// This executable's module handle.
pub fn instance() -> *mut core::ffi::c_void {
    // SAFETY: a null name asks for the calling executable, which is always loaded.
    unsafe { GetModuleHandleW(null()) }
}

/// Shows a message box owned by nobody.
pub fn message(title: &str, text: &str, icon: u32) {
    let (title, text) = (wide(title), wide(text));
    // SAFETY: both strings are NUL-terminated and live for the call.
    unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), icon) };
}

/// Asks a question in a message box owned by `owner` (null for none); returns the button chosen.
pub fn ask(owner: HWND, title: &str, text: &str, style: u32) -> i32 {
    let (title, text) = (wide(title), wide(text));
    // SAFETY: both strings are NUL-terminated and live for the call; a stale owner only fails.
    unsafe { MessageBoxW(owner, text.as_ptr(), title.as_ptr(), style) }
}

/// Whether the Windows display language is Chinese.
pub fn system_is_chinese() -> bool {
    // SAFETY: no arguments; returns a language id.
    crate::strings::is_chinese(unsafe { GetUserDefaultUILanguage() })
}

/// The window in front.
pub fn foreground() -> HWND {
    // SAFETY: no arguments.
    unsafe { GetForegroundWindow() }
}

/// Brings `window` to the front (back to the app the user was in).
pub fn activate(window: HWND) {
    if !window.is_null() {
        // SAFETY: Windows checks the handle; a stale one only fails.
        unsafe { SetForegroundWindow(window) };
    }
}

/// The app that owns `window`: its executable name as the id, its file stem as the name.
pub fn app_of(window: HWND) -> Option<SourceApp> {
    if window.is_null() {
        return None;
    }
    let mut process_id = 0u32;
    // SAFETY: `process_id` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(window, &raw mut process_id) };
    // SAFETY: plain call; the handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id) };
    if process.is_null() {
        return None;
    }
    let mut buffer = [0u16; 1024];
    let mut size = buffer.len() as u32;
    // SAFETY: `buffer` holds `size` units; `size` is updated to the length written.
    let found =
        unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &raw mut size) } != 0;
    // SAFETY: `process` was opened above and is closed once.
    unsafe { CloseHandle(process) };
    if !found {
        return None;
    }
    let path = from_wide(&buffer[..size as usize]);
    let path = Path::new(&path);
    let file = path.file_name()?.to_string_lossy().to_lowercase();
    let name = path.file_stem()?.to_string_lossy().into_owned();
    Some(SourceApp {
        bundle_id: file,
        name,
    })
}

/// The modifier keys held now.
pub fn held_keys() -> Held {
    let down = |key: u16| {
        // SAFETY: a plain read of the keyboard state; the high bit (a negative value) means "down".
        let state = unsafe { GetKeyState(i32::from(key)) };
        state < 0
    };
    Held {
        ctrl: down(VK_CONTROL),
        shift: down(VK_SHIFT),
        alt: down(VK_MENU),
    }
}

/// Presses Ctrl+V in the app in front, releasing Shift and Alt first if the shortcut left them down.
pub fn press_paste() {
    let key = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [
        key(VK_SHIFT, true),
        key(VK_MENU, true),
        key(VK_CONTROL, false),
        key(u16::from(b'V'), false),
        key(u16::from(b'V'), true),
        key(VK_CONTROL, true),
    ];
    // SAFETY: `inputs` is an array of initialised INPUT values of the given size.
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
}

/// The pointer position.
pub fn cursor() -> POINT {
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: `point` is a valid out pointer.
    unsafe { GetCursorPos(&raw mut point) };
    point
}

/// The work area (without the taskbar) of the monitor at `point`.
pub fn work_area(point: POINT) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        rcMonitor: rect(),
        rcWork: rect(),
        dwFlags: 0,
    };
    // SAFETY: the nearest monitor always exists; `info` has its size set.
    unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &raw mut info);
    }
    info.rcWork
}

fn rect() -> RECT {
    RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    }
}

/// The name of the lock only one running Supercy holds (per Windows session).
const INSTANCE_LOCK: &str = r"Local\Supercy.SingleInstance";
/// `ASFW_ANY`: any process may bring its window to the front next.
const ASFW_ANY: u32 = u32::MAX;

/// Takes the single-instance lock, held until the process ends; `None` when another Supercy
/// already runs.
pub fn claim_single_instance() -> Option<HANDLE> {
    let name = wide(INSTANCE_LOCK);
    // SAFETY: `name` is NUL-terminated; the last error is read right after the call.
    let (lock, existed) = unsafe {
        let lock = CreateMutexW(null(), 0, name.as_ptr());
        (lock, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    if lock.is_null() {
        return None;
    }
    if existed {
        // SAFETY: our handle to the other instance's lock, closed once.
        unsafe { CloseHandle(lock) };
        return None;
    }
    Some(lock)
}

/// Asks the Supercy already running (its window of `class` titled `title`) to open its history,
/// letting it come to the front.
pub fn wake_running(class: &[u16], title: &str) {
    let title = wide(title);
    // SAFETY: both strings are NUL-terminated; a missing window gives null and nothing is sent.
    unsafe {
        let window = FindWindowW(class.as_ptr(), title.as_ptr());
        if !window.is_null() {
            AllowSetForegroundWindow(ASFW_ANY);
            PostMessageW(window, WM_OPEN_HISTORY, 0, 0);
        }
    }
}

/// The window a paste should go back to: `window`, unless it is Supercy's own or part of the
/// taskbar (the history opened from the tray icon); null then, and nothing is pasted.
pub fn paste_target(window: HWND) -> HWND {
    if window.is_null() {
        return window;
    }
    let mut process_id = 0u32;
    let mut class = [0u16; 128];
    // SAFETY: valid out pointers and buffer sizes.
    let (owner, length) = unsafe {
        GetWindowThreadProcessId(window, &raw mut process_id);
        (
            process_id,
            GetClassNameW(window, class.as_mut_ptr(), class.len() as i32),
        )
    };
    // SAFETY: no arguments.
    let own = owner == unsafe { GetCurrentProcessId() };
    let class = from_wide(&class[..length.max(0) as usize]);
    if own || crate::focus::is_shell_surface(&class) {
        null_mut()
    } else {
        window
    }
}
