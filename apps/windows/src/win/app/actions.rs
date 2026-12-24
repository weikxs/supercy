//! What the app does: messages for its windows, the history window's commands, recording copies,
//! screenshots, recognised text, the tray menu and the settings.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cy_ffi::{CapturedImage, ImageFormat, ImageOrigin, PasteRepresentation};
use windows_sys::Win32::Foundation::{HWND, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, PostQuitMessage, SetTimer};

use super::{
    App, CAPTURE_DELAY_MS, CAPTURE_HOTKEY_ID, CAPTURE_TIMER, HOTKEY_ID, PASTE_TIMER, PREVIEW_CHARS,
    TICK_TIMER, TRAY_TIMER, fill_popup, recorder,
};
use crate::capture::Frozen;
use crate::history::{Action, History};
use crate::input::{
    Command, FALLBACK_CAPTURE_SHORTCUT, FALLBACK_SHORTCUT, HotKey, Registered, modifier,
    register_with_fallback,
};
use crate::paste;
use crate::preferences::Preference;
use crate::saving::import_summary;
use crate::strings::Strings;
use crate::win::capture::{Intent, Selected};
use crate::win::clipboard;
use crate::win::consts::{
    EN_CHANGE, LBN_DBLCLK, LBN_SELCHANGE, WA_INACTIVE, WM_ACTIVATE, WM_CLIPBOARDUPDATE, WM_CLOSE,
    WM_COMMAND, WM_DESTROY, WM_HOTKEY, WM_OPEN_HISTORY, WM_TEXT_FOUND, WM_TIMER,
};
use crate::win::editor;
use crate::win::ocr::Recognized;
use crate::win::pins;
use crate::win::popup::{LIST_ID, SEARCH_ID};
use crate::win::startup;
use crate::win::system::{
    activate, app_of, cursor, foreground, now_ms, paste_target, press_paste, system_is_chinese,
};
use crate::win::tray::MenuItem;

/// The core's default screenshot shortcut, made for macOS.
const MAC_CAPTURE_SHORTCUT: &str = "shift+cmd+2";
/// Time for the app the user was in to take the keyboard back before Ctrl+V is pressed.
const PASTE_DELAY_MS: u32 = 60;
/// A tray click this soon after the history hid is the click that hid it: it does not reopen it.
const REOPEN_GUARD: Duration = Duration::from_millis(300);
const MINUTE_MS: u64 = 60_000;

impl App {
    /// A message for the app's windows; `None` leaves it to the default handling.
    pub(super) fn on_message(
        &mut self,
        window: HWND,
        message: u32,
        wparam: WPARAM,
    ) -> Option<LRESULT> {
        if self.on_sync_message(window, message, wparam).is_some() {
            return Some(0);
        }
        match message {
            WM_CLIPBOARDUPDATE => self.clipboard_changed(),
            WM_HOTKEY => self.toggle_history(),
            WM_OPEN_HISTORY if !self.popup.is_visible() => self.toggle_history(),
            WM_TEXT_FOUND => {
                if let Some(found) = self.ocr.finish(wparam) {
                    self.text_found(found);
                }
            }
            WM_TIMER if wparam == TICK_TIMER => self.tick(),
            WM_TIMER if wparam == TRAY_TIMER => self.show_tray(),
            WM_TIMER if wparam == PASTE_TIMER => {
                // SAFETY: our own timer.
                unsafe { KillTimer(self.window, PASTE_TIMER) };
                press_paste();
            }
            WM_COMMAND if self.popup.is(window) => {
                self.control(wparam & 0xFFFF, (wparam >> 16) as u32 & 0xFFFF);
            }
            WM_ACTIVATE if self.popup.is(window) && wparam & 0xFFFF == WA_INACTIVE => {
                self.hide_history();
            }
            WM_CLOSE if self.popup.is(window) => self.hide_history(),
            WM_DESTROY if window == self.window => {
                // SAFETY: ends the message loop.
                unsafe { PostQuitMessage(0) };
            }
            other if other != 0 && other == self.taskbar_created => self.show_tray(),
            // A copy was recorded on the worker: its expiry may be due sooner than planned.
            other if recorder::is_recorded(other) => self.tick(),
            _ => return None,
        }
        Some(0)
    }

    /// Registers the shortcut from the settings, or the fallback when another app has it, and
    /// says so then, or that none could be registered. The menu ticks the one in use.
    pub(super) fn register_shortcut(&mut self) {
        let wanted = self
            .engine
            .settings()
            .ok()
            .and_then(|settings| HotKey::parse(&settings.history_shortcut))
            .unwrap_or(FALLBACK_SHORTCUT);
        let outcome = register_with_fallback(wanted, FALLBACK_SHORTCUT, |key| {
            self.register(HOTKEY_ID, key)
        });
        self.history_shortcut = outcome.key();
        self.tell_registered(outcome, wanted, self.strings.shortcut_taken);
    }

    /// Registers the screenshot shortcut from the settings, or Ctrl+Alt+A when it is taken or
    /// is still the macOS default (Win+Shift+2 opens the second taskbar app on Windows). Taking
    /// Ctrl+Alt+A in place of the macOS default is not worth a notice; anything else is.
    pub(super) fn register_capture_shortcut(&mut self) {
        let chosen = self
            .engine
            .settings()
            .ok()
            .filter(|settings| settings.capture_shortcut != MAC_CAPTURE_SHORTCUT)
            .and_then(|settings| HotKey::parse(&settings.capture_shortcut));
        let wanted = chosen.unwrap_or(FALLBACK_CAPTURE_SHORTCUT);
        let outcome = register_with_fallback(wanted, FALLBACK_CAPTURE_SHORTCUT, |key| {
            self.register(CAPTURE_HOTKEY_ID, key)
        });
        self.tell_registered(outcome, wanted, self.strings.capture_shortcut_taken);
    }

    /// Says when a shortcut was replaced (`taken` names the replacement) or none was left.
    fn tell_registered(&mut self, outcome: Registered, wanted: HotKey, taken: &str) {
        match outcome {
            Registered::Wanted(_) => {}
            Registered::Fallback(key) => self.notify(taken.replace("{}", &key.label()), false),
            Registered::Unavailable => {
                let text = self
                    .strings
                    .shortcut_unavailable
                    .replace("{}", &wanted.label());
                self.notify(text, true);
            }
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

    /// Copies, pins or reads the area chosen on the frozen screen. A copied or pinned screenshot
    /// is kept in the history (even while recording is paused, as on macOS); for its text only
    /// the text is.
    /// Returns the PNG to save when the area is to be saved (the dialog runs once the app is
    /// no longer borrowed).
    pub(super) fn finish_capture(
        &mut self,
        frozen: &Frozen,
        selected: &Selected,
    ) -> Option<Vec<u8>> {
        let pixels = frozen.crop(selected.area)?;
        if selected.intent == Intent::Read {
            self.ocr.start(pixels, self.window);
            return None;
        }
        let shot = crate::capture::shot(&pixels)?;
        let to_save = (selected.intent == Intent::Save).then(|| shot.png.clone());
        match selected.intent {
            Intent::Pin => {
                let at = (selected.area.x, selected.area.y);
                pins::open(&pixels, shot.png.clone(), Some(at), self.strings);
            }
            Intent::Copy => {
                let picture = PasteRepresentation::Image {
                    format: ImageFormat::Png,
                    width: shot.width,
                    height: shot.height,
                    bytes: shot.png.clone(),
                };
                // Recorded below as a screenshot, not again as a copy.
                clipboard::write(self.window, &paste::outputs(&[picture], false));
            }
            // Saved by the caller, and kept in the history; not copied.
            Intent::Save | Intent::Read => {}
            Intent::Edit => {
                let engine = Arc::clone(&self.engine);
                if !editor::open(shot.png.clone(), engine, self.strings) {
                    self.notify(self.strings.editor_open_failed.to_owned(), true);
                }
            }
        }
        let image = CapturedImage {
            format: ImageFormat::Png,
            bytes: shot.png,
            width: shot.width,
            height: shot.height,
            thumbnail: shot.thumbnail,
            origin: ImageOrigin::Screenshot,
            annotation: None,
        };
        if let Err(error) = self.engine.ingest_image(image, now_ms()) {
            self.notify(error.to_string(), true);
        }
        to_save
    }

    /// Exports the pinned items to `path`, saying how many.
    pub(super) fn export_pins(&mut self, path: String) {
        match self.engine.export_pins(path) {
            Ok(count) => {
                let text = self.strings.pins_exported.replace("{}", &count.to_string());
                self.notify(text, false);
            }
            Err(error) => self.notify(error.to_string(), true),
        }
    }

    /// Imports pinned items from `path`, saying what happened.
    pub(super) fn import_pins(&mut self, path: String) {
        match self.engine.import_pins(path, now_ms()) {
            Ok(result) => {
                let text = import_summary(&result, self.strings);
                self.notify(text, false);
            }
            Err(error) => self.notify(error.to_string(), true),
        }
    }

    /// Records a clipboard change, unless Supercy made it itself (pasting, a screenshot): of its
    /// own writes only the one whose sequence number was noted is recorded. The source is the
    /// app that owns the clipboard, not whatever window is in front. The snapshot is made on
    /// the recorder's thread, as converting a large bitmap takes a while.
    fn clipboard_changed(&mut self) {
        let owner = clipboard::owner();
        if owner == self.window {
            let recorded = self.recorded_write == Some(clipboard::sequence());
            if !recorded {
                return;
            }
            self.recorded_write = None;
        }
        let Some(formats) = clipboard::read(self.window) else {
            return;
        };
        let copier = if owner.is_null() || owner == self.window {
            foreground()
        } else {
            owner
        };
        if !self.recorder.record(formats, app_of(copier), now_ms()) {
            self.tick();
        }
    }

    /// Expires what is due (sensitive items, old history) and schedules the next time.
    pub(super) fn tick(&mut self) {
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
        self.previous = paste_target(foreground());
        self.history = Some(History::new(
            Arc::clone(&self.engine),
            self.strings.default_group,
        ));
        self.popup.show_at(cursor());
        self.refill();
    }

    /// A left click on the tray icon: the click itself hides an open history (it takes the
    /// focus), so a click right after that hide leaves it closed instead of reopening it.
    pub(super) fn tray_click(&mut self) {
        let just_hidden = self
            .hidden_at
            .is_some_and(|hidden| Instant::now().duration_since(hidden) < REOPEN_GUARD);
        if !just_hidden {
            self.toggle_history();
        }
    }

    pub(super) fn hide_history(&mut self) {
        if self.popup.is_visible() {
            self.hidden_at = Some(Instant::now());
        }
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

    pub(super) fn refill(&self) {
        if let Some(history) = &self.history {
            fill_popup(&self.popup, history, self.strings);
        }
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

    pub(super) fn command(&mut self, command: Command) {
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
                let written = clipboard::write(self.window, &choice.outputs);
                activate(self.previous);
                // Ctrl+V only when the clipboard holds the choice and there is an app to paste
                // into: otherwise it would paste whatever was there before.
                if written && choice.paste && !self.previous.is_null() {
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
                    pins::open(&pixels, png, None, self.strings);
                }
            }
            Action::IgnoreApp { id, name } => {
                if self.ignore_app(id) {
                    let note = self.strings.app_ignored.replace("{}", &name);
                    self.popup.set_hints(&note);
                }
            }
            Action::EditImage(png) => {
                self.hide_history();
                if !editor::open(png, Arc::clone(&self.engine), self.strings) {
                    self.notify(self.strings.editor_open_failed.to_owned(), true);
                }
            }
            Action::EditSaved(saved) => {
                self.hide_history();
                if !editor::open_saved(saved, Arc::clone(&self.engine), self.strings) {
                    self.notify(self.strings.editor_open_failed.to_owned(), true);
                }
            }
            Action::ReadImage(png) => {
                self.hide_history();
                if let Some(pixels) = crate::image::decode_png(&png) {
                    self.ocr.start(pixels, self.window);
                }
            }
            Action::Failed(reason) => self.notify(reason, true),
        }
    }

    /// Copies recognised text, which the history records like a copy, or says there was none.
    fn text_found(&mut self, text: Recognized) {
        match text {
            Recognized::Text(text) => {
                let outputs = paste::outputs(&[PasteRepresentation::PlainText { text }], true);
                self.recorded_write =
                    clipboard::write(self.window, &outputs).then(clipboard::sequence);
            }
            Recognized::Nothing => self.notify(self.strings.no_text_found.to_owned(), false),
        }
    }

    /// Saves a choice of the Settings menu; a new language applies to the texts at once.
    pub(super) fn prefer(&mut self, preference: Preference) {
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
                    self.register_shortcut();
                }
                if saved.capture_shortcut != settings.capture_shortcut {
                    // SAFETY: as above.
                    unsafe { UnregisterHotKey(self.window, CAPTURE_HOTKEY_ID) };
                    self.register_capture_shortcut();
                }
            }
            Err(error) => self.notify(error.to_string(), true),
        }
    }

    /// Adds `id` to the ignored apps; false when the settings could not be saved.
    fn ignore_app(&mut self, id: String) -> bool {
        let Ok(mut settings) = self.engine.settings() else {
            return false;
        };
        if !settings.ignored_apps.contains(&id) {
            settings.ignored_apps.push(id);
        }
        match self.engine.update_settings(settings) {
            Ok(_) => true,
            Err(error) => {
                self.notify(error.to_string(), true);
                false
            }
        }
    }

    /// Records the copies of the ignored app at `index` again.
    pub(super) fn record_again(&mut self, index: usize) {
        let Ok(mut settings) = self.engine.settings() else {
            return;
        };
        if index >= settings.ignored_apps.len() {
            return;
        }
        settings.ignored_apps.remove(index);
        if let Err(error) = self.engine.update_settings(settings) {
            self.notify(error.to_string(), true);
        }
    }

    pub(super) fn menu(&mut self, item: MenuItem) {
        let now = now_ms();
        let done = match item {
            MenuItem::Capture => {
                // After the menu has faded, so it is not in the screenshot.
                // SAFETY: our own timer on our window.
                unsafe { SetTimer(self.window, CAPTURE_TIMER, CAPTURE_DELAY_MS, None) };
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
                if !startup::set(!startup::is_enabled()) {
                    self.notify(self.strings.start_with_windows_failed.to_owned(), true);
                }
                Ok(())
            }
            // Handled with their file dialogs before the app is borrowed.
            MenuItem::ExportPins | MenuItem::ImportPins => Ok(()),
            MenuItem::Quit => {
                // SAFETY: ends the message loop; `finish` then cleans up.
                unsafe { PostQuitMessage(0) };
                Ok(())
            }
        };
        if let Err(error) = done {
            self.notify(error.to_string(), true);
        }
    }
}
