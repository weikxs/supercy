//! The tray app: one hidden window gets the clipboard changes, the shortcuts, the timers and the
//! tray menu; the history window shows the list. Their window procedure reaches the app through
//! a pointer stored with each window.
//!
//! The app sits in a `RefCell`. Anything that runs its own message loop — a message box, a menu,
//! the screenshot overlay — runs while the app is not borrowed, so clipboard changes, shortcuts
//! and tray clicks arriving meanwhile are handled, not lost: the app queues notices and they are
//! shown once its handler returned.

mod actions;
mod recorder;
mod screenshots;
mod sync;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::process::ExitCode;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::Instant;

use cy_ffi::{Language, SupercyEngine};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::AddClipboardFormatListener;
use windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, HICON, KillTimer, LoadCursorW, MSG, PostMessageW, RegisterClassExW,
    RegisterWindowMessageW, SetTimer, SetWindowLongPtrW, TranslateMessage, WNDCLASSEXW,
};

use super::capture;
use super::consts::{
    COLOR_WINDOW, GWLP_USERDATA, IDC_ARROW, IDYES, MB_ICONERROR, MB_ICONINFORMATION,
    MB_ICONWARNING, MB_YESNO, NIN_BALLOONUSERCLICK, PER_MONITOR_AWARE_V2, WM_CONTEXTMENU,
    WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONUP, WM_RBUTTONUP, WM_SYNC_NOTE, WM_SYSKEYDOWN, WM_TEXT_FOUND,
    WM_TIMER, WS_EX_TOOLWINDOW, WS_POPUP,
};
use super::dialogs::{local_time, open_path, save_path};
use super::keystore::CredentialKeystore;
use super::ocr;
use super::popup::Popup;
use super::startup;
use super::sync::controls::dialog_key;
use super::system::{
    ask, claim_single_instance, held_keys, instance, message, now_ms, system_is_chinese,
    wake_running,
};
use super::tray::{self, Chosen, MenuItem, MenuState};
use crate::demo;
use crate::history::History;
use crate::input;
use crate::saving::{pins_name, screenshot_name};
use crate::strings::Strings;
use crate::text::wide;

const CLASS: &str = "SupercyWindow";
const HOTKEY_ID: i32 = 1;
const CAPTURE_HOTKEY_ID: i32 = 2;
/// The hidden window's title, by which another start of Supercy finds it.
const TRAY_TITLE: &str = "Supercy Tray";
const TICK_TIMER: usize = 1;
const PASTE_TIMER: usize = 2;
const CAPTURE_TIMER: usize = 3;
const TRAY_TIMER: usize = 4;
/// Time for a chosen tray menu item to fade out before the screen is frozen.
const CAPTURE_DELAY_MS: u32 = 250;
/// How often the tray icon is tried again while the taskbar is not ready (at sign-in).
const TRAY_RETRY_MS: u32 = 2_000;
/// Characters of text shown in the preview.
const PREVIEW_CHARS: usize = 4_000;
/// Characters of a row title.
const TITLE_CHARS: usize = 120;

/// A message to show once the handler that queued it has returned.
struct Notice {
    text: String,
    error: bool,
}

struct App {
    engine: Arc<SupercyEngine>,
    strings: &'static Strings,
    window: HWND,
    popup: Popup,
    /// The open history; `None` while the window is hidden.
    history: Option<History>,
    /// The window a paste goes back to; null when it was the taskbar or Supercy itself.
    previous: HWND,
    /// When the history last hid, so a click on the tray icon that hid it does not reopen it.
    hidden_at: Option<Instant>,
    /// The clipboard's sequence number after the one write of Supercy's own that is recorded
    /// (recognised text); its other writes (pasting, screenshots) are not recorded again. A
    /// number, not a flag, so an earlier change still queued never takes the write's place.
    recorded_write: Option<u32>,
    /// Records copies on a worker thread.
    recorder: recorder::Recorder,
    /// The history shortcut registered now; `None` when none could be.
    history_shortcut: Option<input::HotKey>,
    /// The tray icon's image, destroyed after the icon is removed.
    icon: HICON,
    /// `TaskbarCreated`: Explorer restarted, so the tray icon is added again.
    taskbar_created: u32,
    ocr: ocr::Jobs,
    notices: Vec<Notice>,
    /// Sync: its observers' notes, its windows and the network watch.
    sync: sync::SyncUi,
}

/// Starts the tray app and runs until Quit.
#[must_use]
pub fn run() -> ExitCode {
    // SAFETY: called once, before any window exists.
    unsafe { SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2 as *mut core::ffi::c_void) };
    // `--screenshots <folder>`: the README's screenshots with demo data, then quit (no tray, no
    // clipboard, no shortcut, and none of the user's data).
    if let Some(folder) = demo::screenshots_folder(std::env::args_os().skip(1)) {
        return screenshots::run(&folder);
    }
    let class = wide_class();
    // One Supercy per Windows session: starting it again opens the running one's history.
    let Some(_lock) = claim_single_instance() else {
        wake_running(&class, TRAY_TITLE);
        return ExitCode::SUCCESS;
    };
    let fallback = Strings::for_language(Language::System, system_is_chinese());
    let engine = match open_engine() {
        Ok(engine) => engine,
        Err(reason) => {
            message(
                fallback.app_name,
                &format!("{}\n\n{reason}", fallback.open_failed),
                MB_ICONERROR,
            );
            return ExitCode::FAILURE;
        }
    };
    let language = engine
        .settings()
        .map_or(Language::System, |settings| settings.language);
    let strings = Strings::for_language(language, system_is_chinese());
    let Some(window) = create_window(&class) else {
        return ExitCode::FAILURE;
    };
    let app = Box::into_raw(Box::new(RefCell::new(None::<App>)));
    let Some(popup) = Popup::create(&class, app as isize, strings.app_name, strings.hints) else {
        return ExitCode::FAILURE;
    };
    // SAFETY: `window` is ours; the pointer is cleared before the app is freed below.
    unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, app as isize) };
    // SAFETY: `app` was just allocated and is only shared through the windows' pointers.
    let cell = unsafe { &*app };
    let taskbar = wide("TaskbarCreated");
    let recorder = recorder::Recorder::start(window, Arc::clone(&engine));
    *cell.borrow_mut() = Some(App {
        engine,
        strings,
        window,
        popup,
        history: None,
        previous: null_mut(),
        hidden_at: None,
        recorded_write: None,
        recorder,
        history_shortcut: None,
        icon: tray::app_icon(),
        // SAFETY: `taskbar` is NUL-terminated.
        taskbar_created: unsafe { RegisterWindowMessageW(taskbar.as_ptr()) },
        ocr: ocr::Jobs::default(),
        notices: Vec::new(),
        sync: sync::SyncUi::new(window),
    });
    start(cell);
    let code = message_loop(cell);
    finish(cell);
    // SAFETY: both windows are gone (the history window with the app), so nothing reaches the
    // pointer any more; it is freed once.
    drop(unsafe { Box::from_raw(app) });
    code
}

fn open_engine() -> Result<Arc<SupercyEngine>, String> {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .ok_or("APPDATA is not set")?;
    let directory = base.join("Supercy");
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let path = directory.to_string_lossy().into_owned();
    SupercyEngine::open(path, Arc::new(CredentialKeystore), now_ms())
        .map_err(|error| error.to_string())
}

fn wide_class() -> Vec<u16> {
    let class = wide(CLASS);
    let description = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(window_proc),
        hInstance: instance(),
        // SAFETY: a null instance with a predefined id loads a system cursor.
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW as *const u16) },
        hbrBackground: (COLOR_WINDOW + 1) as *mut core::ffi::c_void,
        lpszClassName: class.as_ptr(),
        ..WNDCLASSEXW::default()
    };
    // SAFETY: the description and the class name are valid for the call.
    unsafe { RegisterClassExW(&raw const description) };
    class
}

/// The hidden window that receives the app's messages (never shown).
fn create_window(class: &[u16]) -> Option<HWND> {
    let title = wide(TRAY_TITLE);
    // SAFETY: `class` is registered and both strings are NUL-terminated.
    let window = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance(),
            null(),
        )
    };
    (!window.is_null()).then_some(window)
}

/// Listens to the clipboard, shows the tray icon and registers the shortcuts.
fn start(cell: &RefCell<Option<App>>) {
    if let Some(app) = cell.borrow_mut().as_mut() {
        // SAFETY: plain call on our window.
        unsafe { AddClipboardFormatListener(app.window) };
        app.show_tray();
        app.register_shortcut();
        app.register_capture_shortcut();
        app.tick();
        app.start_sync();
    }
    show_notices(cell);
}

fn finish(cell: &RefCell<Option<App>>) {
    if let Some(mut app) = cell.borrow_mut().take() {
        app.stop_sync();
        // SAFETY: plain calls on our window; the history window goes with `app.popup`.
        unsafe {
            UnregisterHotKey(app.window, HOTKEY_ID);
            UnregisterHotKey(app.window, CAPTURE_HOTKEY_ID);
            SetWindowLongPtrW(app.window, GWLP_USERDATA, 0);
        }
        tray::remove(app.window);
        tray::destroy_icon(app.icon);
        // SAFETY: our window, destroyed once; its pointer was cleared above.
        unsafe { DestroyWindow(app.window) };
        drop(app);
    }
}

fn message_loop(cell: &RefCell<Option<App>>) -> ExitCode {
    let mut msg = MSG::default();
    loop {
        // SAFETY: `msg` is a valid out pointer; 0 means WM_QUIT, -1 an error.
        let result = unsafe { GetMessageW(&raw mut msg, null_mut(), 0, 0) };
        if result <= 0 {
            return if result == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        // Tab, Enter and Esc in the sync windows (their commands are handled like any other).
        if dialog_key(&msg) {
            continue;
        }
        if (msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN) && window_key(cell, &msg) {
            show_notices(cell);
            continue;
        }
        // SAFETY: `msg` came from GetMessageW.
        unsafe {
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }
}

/// A key in the history window: a command, or typing for the search field.
fn window_key(cell: &RefCell<Option<App>>, msg: &MSG) -> bool {
    let Ok(mut guard) = cell.try_borrow_mut() else {
        return false;
    };
    let Some(app) = guard.as_mut() else {
        return false;
    };
    if !app.popup.owns(msg.hwnd) {
        return false;
    }
    match input::command(msg.wParam as u32, held_keys()) {
        Some(command) => {
            app.command(command);
            true
        }
        None => false,
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the pointer is either 0 or the app's cell, alive until it is cleared in `finish`.
    let cell = unsafe {
        (GetWindowLongPtrW(window, GWLP_USERDATA) as *const RefCell<Option<App>>).as_ref()
    };
    if let Some(cell) = cell
        && let Some(result) = handle(cell, window, message, wparam, lparam)
    {
        return result;
    }
    // SAFETY: the default handling of a message for our window.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn handle(
    cell: &RefCell<Option<App>>,
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    if message == tray::CALLBACK {
        tray_event(cell, lparam as u32 & 0xFFFF);
        show_notices(cell);
        return Some(0);
    }
    let capture = (message == WM_HOTKEY && wparam == CAPTURE_HOTKEY_ID as usize)
        || (message == WM_TIMER && wparam == CAPTURE_TIMER);
    if capture {
        capture_flow(cell);
        show_notices(cell);
        return Some(0);
    }
    let result = match cell.try_borrow_mut() {
        Ok(mut guard) => guard
            .as_mut()
            .and_then(|app| app.on_message(window, message, wparam)),
        Err(_)
            if message == WM_TEXT_FOUND
                || message == WM_SYNC_NOTE
                || recorder::is_recorded(message) =>
        {
            // Busy: the result (or the sync notes, or a recorded copy) waits, so ask again later
            // rather than lose it.
            // SAFETY: re-posting the same plain message to our own window.
            unsafe { PostMessageW(window, message, wparam, lparam) };
            Some(0)
        }
        Err(_) => None,
    };
    show_notices(cell);
    result
}

/// Left click opens or closes the history; right click shows the menu (outside the app's
/// borrow, since the menu runs its own message loop and copies may arrive meanwhile).
fn tray_event(cell: &RefCell<Option<App>>, event: u32) {
    let (window, strings, state) = {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(app) = guard.as_mut() else { return };
        if event == WM_LBUTTONUP {
            app.tray_click();
            return;
        }
        if event == NIN_BALLOONUSERCLICK {
            app.notice_clicked();
            return;
        }
        if event != WM_RBUTTONUP && event != WM_CONTEXTMENU {
            return;
        }
        let paused = app
            .engine
            .pause_status(now_ms())
            .is_ok_and(|status| status.paused);
        let settings = app.engine.settings().ok();
        let state = MenuState {
            paused,
            starts_with_windows: startup::is_enabled(),
            sync: app.sync_menu_state(settings.as_ref()),
            settings,
            history_shortcut: app.history_shortcut,
        };
        (app.window, app.strings, state)
    };
    let Some(chosen) = tray::choose(window, strings, &state) else {
        return;
    };
    // The file dialogs run their own message loop: they are shown before the app is borrowed.
    let file = match chosen {
        Chosen::Item(MenuItem::ExportPins) => save_path(
            window,
            &pins_name(local_time()),
            strings.pins_file,
            "*.json",
            "json",
        ),
        Chosen::Item(MenuItem::ImportPins) => open_path(window, strings.pins_file, "*.json"),
        _ => None,
    };
    if let Ok(mut guard) = cell.try_borrow_mut()
        && let Some(app) = guard.as_mut()
    {
        match (chosen, file) {
            (Chosen::Item(MenuItem::ExportPins), Some(path)) => app.export_pins(path),
            (Chosen::Item(MenuItem::ImportPins), Some(path)) => app.import_pins(path),
            (Chosen::Item(MenuItem::ExportPins | MenuItem::ImportPins), None) => {}
            (Chosen::Item(item), _) => app.menu(item),
            (Chosen::Preference(preference), _) => app.prefer(preference),
            (Chosen::RecordAgain(index), _) => app.record_again(index),
            (Chosen::Sync(item), _) => app.sync_menu(item),
        }
    }
}

thread_local! {
    /// Whether a screenshot is under way; the overlay's own message loop also gets the capture
    /// shortcut, which must not start a second one inside it.
    static CAPTURING: Cell<bool> = const { Cell::new(false) };
}

/// A screenshot under way, until dropped.
struct Capturing;

impl Capturing {
    /// `None` while another screenshot is under way.
    fn begin() -> Option<Self> {
        CAPTURING.with(|capturing| (!capturing.replace(true)).then_some(Self))
    }
}

impl Drop for Capturing {
    fn drop(&mut self) {
        CAPTURING.with(|capturing| capturing.set(false));
    }
}

/// Freezes the screen and lets the user drag out an area, without the app borrowed (the overlay
/// runs its own message loop), then hands the result to the app. A capture asked for while one
/// is under way (its overlay or its save dialog open) is ignored.
fn capture_flow(cell: &RefCell<Option<App>>) {
    {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(app) = guard.as_mut() else { return };
        // SAFETY: our own timer; killing one that is not running does nothing.
        unsafe { KillTimer(app.window, CAPTURE_TIMER) };
        app.hide_history();
    }
    let Some(_capturing) = Capturing::begin() else {
        return;
    };
    let Some(frozen) = capture::grab() else {
        return;
    };
    let Some(selected) = capture::select(&frozen) else {
        return;
    };
    let save = {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(app) = guard.as_mut() else { return };
        app.finish_capture(&frozen, &selected)
            .map(|png| (png, app.strings))
    };
    if let Some((png, strings)) = save {
        save_png(cell, &png, strings);
    }
}

/// Asks where to save a PNG and writes it there; a failure is told once the app is free.
fn save_png(cell: &RefCell<Option<App>>, png: &[u8], strings: &'static Strings) {
    let name = screenshot_name(local_time());
    let Some(path) = save_path(null_mut(), &name, strings.png_image, "*.png", "png") else {
        return;
    };
    if let Err(error) = std::fs::write(&path, png)
        && let Ok(mut guard) = cell.try_borrow_mut()
        && let Some(app) = guard.as_mut()
    {
        app.notify(format!("{}\n\n{error}", strings.save_failed), true);
    }
}

/// Lists `history` in `popup` with the key hints (naming a listed snippet group) and the
/// selected row's preview.
fn fill_popup(popup: &Popup, history: &History, strings: &Strings) {
    let rows = history.titles(TITLE_CHARS, strings.image);
    popup.fill(&rows, history.selected(), strings.empty);
    match history.source_name() {
        Some(group) => popup.set_hints(&format!("{group} · {}", strings.snippet_hints)),
        None => popup.set_hints(strings.hints),
    }
    popup.set_preview(&history.preview(PREVIEW_CHARS, strings.image));
}

/// Shows the notices the app queued, then asks its questions, while it is not borrowed.
fn show_notices(cell: &RefCell<Option<App>>) {
    if let Some(title) = show_queued(cell) {
        ask_questions(cell, title);
    }
}

/// Shows the queued notices; returns the title for messages, `None` when the app is busy.
fn show_queued(cell: &RefCell<Option<App>>) -> Option<&'static str> {
    let (notices, title) = {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return None;
        };
        let app = guard.as_mut()?;
        (std::mem::take(&mut app.notices), app.strings.app_name)
    };
    for notice in notices {
        let icon = if notice.error {
            MB_ICONERROR
        } else {
            MB_ICONINFORMATION
        };
        message(title, &notice.text, icon);
    }
    Some(title)
}

/// Asks the sync questions the app queued (removing a device, leaving sync, forgetting the
/// networks) and does what was asked when the answer is yes.
fn ask_questions(cell: &RefCell<Option<App>>, title: &str) {
    loop {
        let (question, text, owner) = {
            let Ok(mut guard) = cell.try_borrow_mut() else {
                return;
            };
            let Some(app) = guard.as_mut() else { return };
            if app.sync.asks.is_empty() {
                return;
            }
            let question = app.sync.asks.remove(0);
            let text = app.ask_text(&question);
            let owner = app.sync.devices_window().unwrap_or(null_mut());
            (question, text, owner)
        };
        if ask(owner, title, &text, MB_YESNO | MB_ICONWARNING) != IDYES {
            continue;
        }
        if let Ok(mut guard) = cell.try_borrow_mut()
            && let Some(app) = guard.as_mut()
        {
            app.answer(question);
        }
        show_queued(cell);
    }
}

impl App {
    /// Queues a message for the user, shown once the current handler returned.
    fn notify(&mut self, text: String, error: bool) {
        self.notices.push(Notice { text, error });
    }

    /// Adds the tray icon; while the taskbar is not ready, tries again every few seconds.
    fn show_tray(&mut self) {
        // SAFETY: our own timers on our window.
        unsafe {
            if tray::add(self.window, self.strings.app_name, self.icon) {
                KillTimer(self.window, TRAY_TIMER);
            } else {
                SetTimer(self.window, TRAY_TIMER, TRAY_RETRY_MS, None);
            }
        }
    }
}
