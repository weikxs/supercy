//! The tray app: one hidden window gets the clipboard changes, the shortcut, the timers and the
//! tray menu; the history window shows the list. Their window procedure reaches the app through
//! a pointer stored with each window; a call that arrives while the app is busy (Windows sends
//! some messages from inside others) gets the default handling.

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::ExitCode;
use std::ptr::{null, null_mut};
use std::sync::Arc;

use cy_ffi::{
    CapturedImage, ImageFormat, ImageOrigin, Language, PasteRepresentation, SupercyEngine,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::AddClipboardFormatListener;
use windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, HICON, KillTimer, LoadCursorW, MSG, PostQuitMessage, RegisterClassExW,
    SetTimer, SetWindowLongPtrW, TranslateMessage, WNDCLASSEXW,
};

use super::capture;
use super::capture::Intent;
use super::clipboard;
use super::consts::{
    COLOR_WINDOW, EN_CHANGE, GWLP_USERDATA, IDC_ARROW, LBN_DBLCLK, LBN_SELCHANGE, MB_ICONERROR,
    MB_ICONINFORMATION, PER_MONITOR_AWARE_V2, WA_INACTIVE, WM_ACTIVATE, WM_CLIPBOARDUPDATE,
    WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONUP,
    WM_OPEN_HISTORY, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_TIMER, WS_EX_TOOLWINDOW, WS_POPUP,
};
use super::keystore::CredentialKeystore;
use super::ocr;
use super::pins;
use super::popup::{LIST_ID, Popup, SEARCH_ID};
use super::startup;
use super::system::{
    activate, app_of, claim_single_instance, cursor, foreground, held_keys, instance, message,
    now_ms, press_paste, system_is_chinese, wake_running,
};
use super::tray::{self, Chosen, MenuItem, MenuState};
use crate::history::{Action, History};
use crate::input::{self, Command, FALLBACK_CAPTURE_SHORTCUT, FALLBACK_SHORTCUT, HotKey, modifier};
use crate::paste;
use crate::preferences::Preference;
use crate::snapshot;
use crate::strings::Strings;

const CLASS: &str = "SupercyWindow";
const HOTKEY_ID: i32 = 1;
const CAPTURE_HOTKEY_ID: i32 = 2;
/// The core's default screenshot shortcut, made for macOS.
const MAC_CAPTURE_SHORTCUT: &str = "shift+cmd+2";
/// The hidden window's title, by which another start of Supercy finds it.
const TRAY_TITLE: &str = "Supercy Tray";
const TICK_TIMER: usize = 1;
const PASTE_TIMER: usize = 2;
/// Time for the app the user was in to take the keyboard back before Ctrl+V is pressed.
const PASTE_DELAY_MS: u32 = 60;
/// Characters of text shown in the preview.
const PREVIEW_CHARS: usize = 4_000;
/// Characters of a row title.
const TITLE_CHARS: usize = 120;
const MINUTE_MS: u64 = 60_000;

struct App {
    engine: Arc<SupercyEngine>,
    strings: &'static Strings,
    window: HWND,
    popup: Popup,
    /// The open history; `None` while the window is hidden.
    history: Option<History>,
    /// The window in front before the history opened: pasting goes back to it.
    previous: HWND,
    /// The clipboard's change counter after Supercy's own write, which is not recorded again.
    own_write: Option<u32>,
    /// The tray icon's image, destroyed after the icon is removed.
    icon: HICON,
}

/// Starts the tray app and runs until Quit.
#[must_use]
pub fn run() -> ExitCode {
    // SAFETY: called once, before any window exists.
    unsafe { SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2 as *mut core::ffi::c_void) };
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
    *cell.borrow_mut() = Some(App {
        engine,
        strings,
        window,
        popup,
        history: None,
        previous: null_mut(),
        own_write: None,
        icon: tray::app_icon(),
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
    let class = crate::text::wide(CLASS);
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
    let title = crate::text::wide(TRAY_TITLE);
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

/// Listens to the clipboard, shows the tray icon and registers the shortcut.
fn start(cell: &RefCell<Option<App>>) {
    let mut taken = None;
    if let Some(app) = cell.borrow_mut().as_mut() {
        // SAFETY: plain calls on our window.
        unsafe { AddClipboardFormatListener(app.window) };
        tray::add(app.window, app.strings.app_name, app.icon);
        taken = app.register_shortcut();
        app.register_capture_shortcut();
        app.tick();
    }
    if let Some((strings, used)) = taken {
        message(
            strings.app_name,
            &strings.shortcut_taken.replace("{}", &used),
            MB_ICONINFORMATION,
        );
    }
}

fn finish(cell: &RefCell<Option<App>>) {
    if let Some(app) = cell.borrow_mut().take() {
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
        if (msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN) && window_key(cell, &msg) {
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
        return tray_event(cell, lparam as u32 & 0xFFFF);
    }
    if message == ocr::WM_TEXT_FOUND {
        // Taken first, so the text is freed even when the app is busy.
        let text = ocr::take(lparam);
        if let Ok(mut guard) = cell.try_borrow_mut()
            && let Some(app) = guard.as_mut()
        {
            app.text_found(text);
        }
        return Some(0);
    }
    let mut guard = cell.try_borrow_mut().ok()?;
    let app = guard.as_mut()?;
    match message {
        WM_CLIPBOARDUPDATE => app.clipboard_changed(),
        WM_HOTKEY if wparam == CAPTURE_HOTKEY_ID as usize => app.capture(),
        WM_HOTKEY => app.toggle_history(),
        WM_OPEN_HISTORY if !app.popup.is_visible() => app.toggle_history(),
        WM_TIMER if wparam == TICK_TIMER => app.tick(),
        WM_TIMER if wparam == PASTE_TIMER => {
            // SAFETY: our own timer.
            unsafe { KillTimer(app.window, PASTE_TIMER) };
            press_paste();
        }
        WM_COMMAND if app.popup.is(window) => {
            app.control(wparam & 0xFFFF, (wparam >> 16) as u32 & 0xFFFF);
        }
        WM_ACTIVATE if app.popup.is(window) && wparam & 0xFFFF == WA_INACTIVE => app.hide_history(),
        WM_CLOSE if app.popup.is(window) => app.hide_history(),
        WM_DESTROY if window == app.window => {
            // SAFETY: ends the message loop.
            unsafe { PostQuitMessage(0) };
        }
        _ => return None,
    }
    Some(0)
}

/// Left click opens the history; right click shows the menu (outside the app's borrow, since the
/// menu runs its own message loop and copies may arrive meanwhile).
fn tray_event(cell: &RefCell<Option<App>>, event: u32) -> Option<LRESULT> {
    let (window, strings, state) = {
        let mut guard = cell.try_borrow_mut().ok()?;
        let app = guard.as_mut()?;
        if event == WM_LBUTTONUP {
            app.toggle_history();
            return Some(0);
        }
        if event != WM_RBUTTONUP && event != WM_CONTEXTMENU {
            return Some(0);
        }
        let paused = app
            .engine
            .pause_status(now_ms())
            .is_ok_and(|status| status.paused);
        let state = MenuState {
            paused,
            starts_with_windows: startup::is_enabled(),
            settings: app.engine.settings().ok(),
        };
        (app.window, app.strings, state)
    };
    let chosen = tray::choose(window, strings, &state)?;
    if let Some(app) = cell.try_borrow_mut().ok()?.as_mut() {
        match chosen {
            Chosen::Item(item) => app.menu(item),
            Chosen::Preference(preference) => app.prefer(preference),
        }
    }
    Some(0)
}

impl App {
    /// Registers the shortcut from the settings, or the fallback when another app has it; returns
    /// the texts and the fallback's label to tell the user, then.
    fn register_shortcut(&self) -> Option<(&'static Strings, String)> {
        let wanted = self
            .engine
            .settings()
            .ok()
            .and_then(|settings| HotKey::parse(&settings.history_shortcut))
            .unwrap_or(FALLBACK_SHORTCUT);
        if self.register(HOTKEY_ID, wanted) {
            return None;
        }
        (wanted != FALLBACK_SHORTCUT && self.register(HOTKEY_ID, FALLBACK_SHORTCUT))
            .then(|| (self.strings, FALLBACK_SHORTCUT.label()))
    }

    /// Registers the screenshot shortcut from the settings, or Ctrl+Alt+A when it is taken or
    /// is still the macOS default (Win+Shift+2 opens the second taskbar app on Windows). The tray
    /// menu takes screenshots either way, so nothing is said when both are taken.
    fn register_capture_shortcut(&self) {
        let wanted = self
            .engine
            .settings()
            .ok()
            .filter(|settings| settings.capture_shortcut != MAC_CAPTURE_SHORTCUT)
            .and_then(|settings| HotKey::parse(&settings.capture_shortcut))
            .unwrap_or(FALLBACK_CAPTURE_SHORTCUT);
        if !self.register(CAPTURE_HOTKEY_ID, wanted) {
            self.register(CAPTURE_HOTKEY_ID, FALLBACK_CAPTURE_SHORTCUT);
        }
    }

    fn register(&self, id: i32, key: HotKey) -> bool {
        // SAFETY: plain call on our window.
        unsafe {
            RegisterHotKey(
                self.window,
                id,
                key.modifiers | modifier::NO_REPEAT,
                key.key,
            ) != 0
        }
    }

    /// Freezes the screen, lets the user drag out an area, then copies it and keeps it in the
    /// history as a screenshot (kept even while recording is paused, as on macOS).
    fn capture(&mut self) {
        self.hide_history();
        let Some(frozen) = capture::grab() else {
            return;
        };
        let Some(selected) = capture::select(&frozen) else {
            return;
        };
        let Some(pixels) = frozen.crop(selected.area) else {
            return;
        };
        let Some(shot) = crate::capture::shot(&pixels) else {
            return;
        };
        if selected.intent == Intent::Read {
            // Only the text is wanted: nothing is recorded but the copied text.
            ocr::recognize_later(pixels, self.window);
            return;
        }
        if selected.intent == Intent::Pin {
            // Pinned where it was taken; recorded once, not copied.
            let at = (selected.area.x, selected.area.y);
            pins::open(
                &pixels,
                shot.png.clone(),
                Some(at),
                self.strings,
                self.window,
            );
        } else {
            let picture = PasteRepresentation::Image {
                format: ImageFormat::Png,
                width: shot.width,
                height: shot.height,
                bytes: shot.png.clone(),
            };
            if clipboard::write(self.window, &paste::outputs(&[picture], false)) {
                self.own_write = Some(clipboard::sequence());
            }
        }
        let image = CapturedImage {
            format: ImageFormat::Png,
            bytes: shot.png,
            width: shot.width,
            height: shot.height,
            thumbnail: shot.thumbnail,
            origin: ImageOrigin::Screenshot,
        };
        if let Err(error) = self.engine.ingest_image(image, now_ms()) {
            message(self.strings.app_name, &error.to_string(), MB_ICONERROR);
        }
    }

    fn clipboard_changed(&mut self) {
        let sequence = clipboard::sequence();
        if self.own_write.take() == Some(sequence) {
            return;
        }
        let Some(formats) = clipboard::read(self.window) else {
            return;
        };
        let source = app_of(foreground());
        if let Ok(result) = self
            .engine
            .ingest(snapshot::snapshot(formats, source, now_ms()))
        {
            self.schedule_tick(result.next_tick_ms);
        }
    }

    /// Expires what is due (sensitive items, old history) and schedules the next time.
    fn tick(&mut self) {
        // SAFETY: our own timer; killing a missing one does nothing.
        unsafe { KillTimer(self.window, TICK_TIMER) };
        if let Ok(next) = self.engine.tick(now_ms()) {
            self.schedule_tick(next);
        }
    }

    fn schedule_tick(&self, next_ms: Option<u64>) {
        let Some(next) = next_ms else { return };
        let delay = u32::try_from(next.saturating_sub(now_ms()).max(1)).unwrap_or(u32::MAX);
        // SAFETY: our own timer on our window.
        unsafe { SetTimer(self.window, TICK_TIMER, delay, None) };
    }

    fn toggle_history(&mut self) {
        if self.popup.is_visible() {
            self.hide_history();
            return;
        }
        self.tick();
        self.previous = foreground();
        self.history = Some(History::new(
            Arc::clone(&self.engine),
            self.strings.default_group,
        ));
        self.popup.show_at(cursor());
        self.refill();
    }

    fn hide_history(&mut self) {
        self.popup.hide();
        self.history = None;
    }

    /// Shows the selected row's text beside the list.
    fn show_preview(&self) {
        let text = self
            .history
            .as_ref()
            .map(|history| history.preview(PREVIEW_CHARS, self.strings.image))
            .unwrap_or_default();
        self.popup.set_preview(&text);
    }

    fn refill(&self) {
        let Some(history) = &self.history else { return };
        let rows = history.titles(TITLE_CHARS, self.strings.image);
        self.popup
            .fill(&rows, history.selected(), self.strings.empty);
        // The hints line says which snippet group is listed.
        match history.source_name() {
            Some(group) => self
                .popup
                .set_hints(&format!("{group} · {}", self.strings.snippet_hints)),
            None => self.popup.set_hints(self.strings.hints),
        }
        self.show_preview();
    }

    /// A notification from a control: typing in the search field, a click or double click in the list.
    fn control(&mut self, id: usize, code: u32) {
        match (id, code) {
            (SEARCH_ID, EN_CHANGE) => {
                let query = self.popup.search_text();
                if let Some(history) = self.history.as_mut() {
                    history.set_query(&query);
                }
                self.refill();
            }
            (LIST_ID, LBN_SELCHANGE) => {
                if let (Some(history), Some(row)) = (self.history.as_mut(), self.popup.selection())
                {
                    history.select(row);
                }
                self.show_preview();
            }
            (LIST_ID, LBN_DBLCLK) => self.command(Command::Choose {
                plain: false,
                copy_only: false,
            }),
            _ => {}
        }
    }

    fn command(&mut self, command: Command) {
        let Some(history) = self.history.as_mut() else {
            return;
        };
        match history.apply(command, now_ms()) {
            Action::Nothing => {}
            Action::Moved => {
                if let Some(row) = history.selected() {
                    self.popup.select(row);
                }
                self.show_preview();
            }
            Action::Reloaded => self.refill(),
            Action::Close => self.hide_history(),
            Action::Use(choice) => {
                self.hide_history();
                if clipboard::write(self.window, &choice.outputs) {
                    self.own_write = Some(clipboard::sequence());
                }
                activate(self.previous);
                if choice.paste {
                    // SAFETY: our own timer on our window.
                    unsafe { SetTimer(self.window, PASTE_TIMER, PASTE_DELAY_MS, None) };
                }
            }
            Action::Added(group) => {
                let note = self.strings.added_to_group.replace("{}", &group);
                self.popup.set_hints(&note);
            }
            Action::PinImage(png) => {
                self.hide_history();
                if let Some(pixels) = crate::image::decode_png(&png) {
                    pins::open(&pixels, png, None, self.strings, self.window);
                }
            }
            Action::ReadImage(png) => {
                self.hide_history();
                if let Some(pixels) = crate::image::decode_png(&png) {
                    ocr::recognize_later(pixels, self.window);
                }
            }
            Action::Failed(reason) => message(self.strings.app_name, &reason, MB_ICONERROR),
        }
    }

    /// Copies recognised text (the history records it like any copy), or says there was none.
    fn text_found(&mut self, text: Option<String>) {
        match text {
            Some(text) => {
                let outputs = paste::outputs(&[PasteRepresentation::PlainText { text }], true);
                clipboard::write(self.window, &outputs);
            }
            None => message(
                self.strings.app_name,
                self.strings.no_text_found,
                MB_ICONINFORMATION,
            ),
        }
    }

    /// Saves a choice of the Settings menu; a new language applies to the texts at once.
    fn prefer(&mut self, preference: Preference) {
        let Ok(settings) = self.engine.settings() else {
            return;
        };
        match self.engine.update_settings(preference.applied(&settings)) {
            Ok(saved) => {
                self.strings = Strings::for_language(saved.language, system_is_chinese());
                self.popup.set_hints(self.strings.hints);
                if saved.history_shortcut != settings.history_shortcut {
                    // SAFETY: plain call on our window; registering again replaces nothing else.
                    unsafe { UnregisterHotKey(self.window, HOTKEY_ID) };
                    if let Some((strings, used)) = self.register_shortcut() {
                        message(
                            strings.app_name,
                            &strings.shortcut_taken.replace("{}", &used),
                            MB_ICONINFORMATION,
                        );
                    }
                }
            }
            Err(error) => message(self.strings.app_name, &error.to_string(), MB_ICONERROR),
        }
    }

    fn menu(&mut self, item: MenuItem) {
        let now = now_ms();
        // A refused change leaves the state as it was; the menu shows the real state next time.
        let _ = match item {
            MenuItem::Capture => {
                self.capture();
                Ok(())
            }
            MenuItem::Open => {
                self.toggle_history();
                Ok(())
            }
            MenuItem::Pause15 => self.engine.pause(Some(now + 15 * MINUTE_MS)),
            MenuItem::Pause60 => self.engine.pause(Some(now + 60 * MINUTE_MS)),
            MenuItem::PauseOpen => self.engine.pause(None),
            MenuItem::Resume => self.engine.resume(),
            MenuItem::SkipNext => self.engine.skip_next(),
            MenuItem::Clear => self.engine.clear(true).map(|_| ()),
            MenuItem::StartWithWindows => {
                startup::set(!startup::is_enabled());
                Ok(())
            }
            MenuItem::Quit => {
                // SAFETY: ends the message loop; `finish` then cleans up.
                unsafe { PostQuitMessage(0) };
                Ok(())
            }
        };
    }
}
