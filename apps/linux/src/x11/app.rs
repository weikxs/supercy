//! The tray app: opens the store, starts the clipboard watcher, the shortcut, the tray icon and
//! sync, and handles what they report on the main thread, where GTK runs.

mod shots;
mod sync;
mod window;

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::process::ExitCode;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use async_channel::Receiver;
use cy_ffi::{Language, SupercyEngine, SupercyError};
use gtk4 as gtk;
use gtk4::glib::translate::IntoGlib;
use gtk4::prelude::*;
use gtk4::{gdk, gio, glib};

use super::hotkey::{Purpose, Shortcut};
use super::keys::Keys;
use super::keystore::SecretServiceKeystore;
use super::pictures::Loader;
use super::popup::{self, Popup};
use super::screen::Screen;
use super::shots::Desk;
use super::tray::{MenuState, Tray, TrayAction};
use super::{APP_ID, Event, clipboard, dialogs, hooks, log, now_ms};
use crate::autostart;
use crate::config::{self, Config};
use crate::dirs::Dirs;
use crate::history::{self, Action, History};
use crate::input::{
    self, FALLBACK_CAPTURE_SHORTCUT, FALLBACK_SHORTCUT, Held, HotKey, capture_shortcut,
};
use crate::pictures::{CACHE_CAPACITY, Cache};
use crate::preferences::Preference;
use crate::session::Session;
use crate::strings::{self, Strings};
use sync::SyncUi;

/// Characters of a row title.
const TITLE_CHARS: usize = 160;
/// Characters of text shown beside the list (as on Windows).
const PREVIEW_CHARS: usize = 4_000;
/// Time for the history window to go away before the window in front gets the focus back.
const REFOCUS_DELAY: Duration = Duration::from_millis(60);
/// Time for that window to take the focus before the paste keys are pressed.
const PASTE_DELAY: Duration = Duration::from_millis(120);
/// How often the core's timers (sensitive items that expire) run, in seconds.
const TICK_SECONDS: u32 = 30;

/// Runs the app until Quit.
pub(crate) fn run(session: Session) -> ExitCode {
    let chinese = strings::system_is_chinese(|name| std::env::var(name).ok());
    let fallback = Strings::for_language(Language::System, chinese);
    if session == Session::Headless {
        log("no X display (DISPLAY is not set)");
        return ExitCode::FAILURE;
    }
    let application = gtk::Application::new(Some(APP_ID), gio::ApplicationFlags::default());
    let failed = Rc::new(Cell::new(false));
    let running: Rc<RefCell<Option<Rc<App>>>> = Rc::default();
    {
        let failed = Rc::clone(&failed);
        let running = Rc::clone(&running);
        application.connect_activate(move |application| {
            // Started again (a second launch, or the menu entry): show the history.
            let current = running.borrow().clone();
            if let Some(app) = current {
                app.open_history(None, 0);
                return;
            }
            if session == Session::Wayland {
                failed.set(true);
                hooks::note("wayland");
                dialogs::show(
                    application,
                    fallback.app_name,
                    fallback.x11_only,
                    &[fallback.ok],
                    |_| {},
                );
                return;
            }
            match App::start(application, chinese) {
                Ok(app) => *running.borrow_mut() = Some(app),
                Err(message) => {
                    failed.set(true);
                    log(&message);
                    hooks::note("failed");
                    dialogs::show(
                        application,
                        fallback.app_name,
                        &message,
                        &[fallback.ok],
                        |_| {},
                    );
                }
            }
        });
    }
    // Supercy's own arguments are not GTK's.
    application.run_with_args::<&str>(&[]);
    if let Some(app) = running.borrow_mut().take() {
        app.stop();
    }
    if failed.get() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

pub(crate) struct App {
    application: gtk::Application,
    /// Keeps the app running without a window.
    _hold: gio::ApplicationHoldGuard,
    engine: Arc<SupercyEngine>,
    strings: Cell<&'static Strings>,
    chinese: bool,
    dirs: Dirs,
    config: Config,
    popup: Popup,
    /// The open history; `None` while the window is hidden.
    history: RefCell<Option<History>>,
    /// The window a paste goes back to; `None` when opened from the tray.
    previous: Cell<Option<u32>>,
    shortcut: Shortcut,
    keys: Option<Keys>,
    tray: RefCell<Option<Tray>>,
    sync: SyncUi,
    /// Decodes the window's pictures off the main thread.
    pictures: Loader,
    /// Decoded thumbnails, the most recently shown kept.
    thumbnails: RefCell<Cache<gdk::Texture>>,
    /// The image item whose larger picture is shown or asked for.
    previewed: RefCell<Option<String>>,
    /// What screenshots, pins and the editor share.
    desk: Rc<Desk>,
    /// A screenshot is being taken (the area is being chosen).
    capturing: Cell<bool>,
}

impl App {
    /// Opens the store and starts everything; the message to show when that fails.
    fn start(application: &gtk::Application, chinese: bool) -> Result<Rc<Self>, String> {
        let fallback = Strings::for_language(Language::System, chinese);
        let dirs = Dirs::resolve(|name| std::env::var(name).ok())
            .ok_or("Supercy needs a home folder (HOME is not set).")?;
        for folder in [&dirs.data, &dirs.config] {
            std::fs::create_dir_all(folder)
                .map_err(|error| format!("{}: {error}", folder.display()))?;
        }
        let engine = open_engine(&dirs.data).map_err(|error| {
            let hint = matches!(
                error,
                SupercyError::Keystore { .. } | SupercyError::KeyMissing { .. }
            );
            let hint = if hint { fallback.keyring_hint } else { "" };
            format!("{}\n\n{error}\n\n{hint}", fallback.open_failed)
                .trim_end()
                .to_owned()
        })?;
        let language = engine
            .settings()
            .map_or(Language::System, |settings| settings.language);
        let strings = Strings::for_language(language, chinese);
        let (sender, receiver) = async_channel::unbounded();
        clipboard::spawn(Arc::clone(&engine), sender.clone())
            .map_err(|error| format!("Supercy could not watch the clipboard: {error}"))?;
        let shortcut = Shortcut::start(sender.clone())
            .map_err(|error| format!("Supercy could not reach the X server: {error}"))?;
        let keys = Keys::connect()
            .inspect_err(|error| log(&format!("pasting is off: {error}")))
            .ok();
        let pictures = Loader::start(Arc::clone(&engine), sender.clone());
        let screen = Screen::connect()
            .inspect_err(|error| log(&format!("screenshots are off: {error}")))
            .ok();
        let desk = Rc::new(Desk {
            application: application.clone(),
            engine: Arc::clone(&engine),
            screen,
        });
        let app = Rc::new(Self {
            application: application.clone(),
            _hold: application.hold(),
            config: load_config(&dirs.config),
            engine,
            strings: Cell::new(strings),
            chinese,
            dirs,
            popup: Popup::new(application, strings),
            history: RefCell::new(None),
            previous: Cell::new(None),
            shortcut,
            keys,
            tray: RefCell::new(None),
            sync: SyncUi::new(sender.clone()),
            pictures,
            thumbnails: RefCell::new(Cache::new(CACHE_CAPACITY)),
            previewed: RefCell::new(None),
            desk,
            capturing: Cell::new(false),
        });
        app.connect_popup();
        app.grab_shortcut();
        app.grab_capture_shortcut();
        *app.tray.borrow_mut() = Tray::start(&app.menu_state(), sender);
        listen(&app, receiver);
        app.start_sync();
        start_ticks(&app);
        hooks::note("ready");
        Ok(app)
    }

    fn stop(&self) {
        self.stop_sync();
        self.shortcut.release_all();
    }

    fn handle(self: &Rc<Self>, event: Event) {
        match event {
            Event::Recorded(outcome) => {
                hooks::note(&format!("recorded {outcome}"));
                if let Some(history) = self.history.borrow_mut().as_mut() {
                    history.refresh();
                }
                self.show_rows();
            }
            Event::HotKey { previous, time } => {
                if self.popup.is_visible() {
                    self.close_history();
                } else {
                    self.open_history(previous, time);
                }
            }
            Event::CaptureKey => self.capture(false),
            Event::Tray(action) => self.tray_action(action),
            Event::SyncNote => self.take_sync_notes(),
            Event::Picture { id, preview, image } => {
                let texture = image.and_then(popup::texture);
                if preview {
                    self.show_preview_picture(&id, texture.as_ref());
                } else {
                    self.show_thumbnail(&id, texture);
                }
            }
        }
    }

    fn tray_action(self: &Rc<Self>, action: TrayAction) {
        match action {
            TrayAction::OpenHistory => self.open_history(None, 0),
            TrayAction::Capture => self.capture(true),
            TrayAction::TogglePause => {
                let paused = self
                    .engine
                    .pause_status(now_ms())
                    .is_ok_and(|status| status.paused);
                let result = if paused {
                    self.engine.resume()
                } else {
                    self.engine.pause(None)
                };
                if let Err(error) = result {
                    log(&format!("pausing failed: {error}"));
                }
            }
            TrayAction::Preference(preference) => self.change(preference),
            TrayAction::ToggleStartAtLogin => self.toggle_start_at_login(),
            TrayAction::ClearHistory => self.ask_to_clear(),
            TrayAction::RecordAgain(index) => self.record_again(index),
            TrayAction::Sync(item) => self.sync_menu(item),
            TrayAction::Quit => self.application.quit(),
        }
        self.update_tray();
    }

    /// Shows the history; `previous` is the window to paste into afterwards.
    fn open_history(&self, previous: Option<u32>, time: u32) {
        self.previous.set(previous);
        let default_group = self.strings.get().default_group;
        *self.history.borrow_mut() = Some(History::new(Arc::clone(&self.engine), default_group));
        self.show_rows();
        self.popup.show(time);
        hooks::note("opened");
    }

    fn close_history(&self) {
        self.popup.hide();
        *self.history.borrow_mut() = None;
        *self.previewed.borrow_mut() = None;
        self.popup.set_preview_picture(None);
        hooks::note("closed");
    }

    fn connect_popup(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.popup.entry.connect_changed(move |entry| {
            with(&weak, |app| app.on_query(&entry.text()));
        });
        let weak = Rc::downgrade(self);
        self.popup.list.connect_row_activated(move |_, row| {
            let index = usize::try_from(row.index()).ok();
            with(&weak, |app| {
                if let Some(index) = index {
                    app.choose_row(index);
                }
            });
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let held = Held {
                ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
                shift: state.contains(gdk::ModifierType::SHIFT_MASK),
                alt: state.contains(gdk::ModifierType::ALT_MASK),
            };
            let Some(command) = input::command(key.into_glib(), held) else {
                return glib::Propagation::Proceed;
            };
            with(&weak, |app| app.command(command));
            glib::Propagation::Stop
        });
        self.popup.window.add_controller(keys);
        // Clicking elsewhere closes the history, as a menu would.
        let weak = Rc::downgrade(self);
        self.popup.window.connect_is_active_notify(move |window| {
            if !window.is_active() && window.is_visible() {
                with(&weak, |app| app.close_history());
            }
        });
    }

    fn on_query(&self, query: &str) {
        let changed = self
            .history
            .borrow_mut()
            .as_mut()
            .map(|history| history.set_query(query))
            .is_some();
        if changed {
            self.show_rows();
        }
    }

    fn choose_row(self: &Rc<Self>, row: usize) {
        let action = {
            let mut open = self.history.borrow_mut();
            let Some(history) = open.as_mut() else {
                return;
            };
            history.select(row);
            history.choose(row, false, false, now_ms())
        };
        self.act(action);
    }

    fn command(self: &Rc<Self>, command: input::Command) {
        let action = {
            let mut open = self.history.borrow_mut();
            let Some(history) = open.as_mut() else {
                return;
            };
            history.apply(command, now_ms())
        };
        self.act(action);
    }

    fn act(self: &Rc<Self>, action: Action) {
        match action {
            Action::Nothing => {}
            Action::Moved => {
                let selected = self.history.borrow().as_ref().and_then(History::selected);
                self.popup.select(selected);
                self.show_preview();
            }
            Action::Reloaded => self.show_rows(),
            Action::Close => self.close_history(),
            Action::Use(choice) => {
                let written = clipboard::write(&choice.outputs);
                self.close_history();
                hooks::note(if written { "used" } else { "write-failed" });
                if written && choice.paste {
                    self.paste_later();
                }
            }
            Action::Added(group) => {
                let note = self.strings.get().added_to_group.replace("{}", &group);
                self.popup.set_hint(&note);
                hooks::note(&format!("added {group}"));
            }
            Action::IgnoreApp { id, name } => {
                if self.ignore_app(id) {
                    let note = self.strings.get().app_ignored.replace("{}", &name);
                    self.popup.set_hint(&note);
                    hooks::note(&format!("ignored {name}"));
                    self.update_tray();
                }
            }
            Action::PinImage(png) => {
                self.close_history();
                self.pin_image(&png);
            }
            Action::EditImage(png) => {
                self.close_history();
                self.edit_image(png);
            }
            Action::EditSaved(saved) => {
                self.close_history();
                self.edit_saved(saved);
            }
            Action::NoTextRecognition => {
                self.popup
                    .set_hint(self.strings.get().shots.no_text_recognition);
                hooks::note("no-ocr");
            }
            Action::Failed(message) => log(&message),
        }
    }

    /// Gives the window in front the focus back, then presses the paste keys.
    fn paste_later(self: &Rc<Self>) {
        let Some(window) = self.previous.take() else {
            return;
        };
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(REFOCUS_DELAY, move || {
            with(&weak, |app| {
                let Some(keys) = &app.keys else {
                    return;
                };
                keys.activate(window);
                let weak = Rc::downgrade(app);
                glib::timeout_add_local_once(PASTE_DELAY, move || {
                    with(&weak, |app| app.press_paste_keys());
                });
            });
        });
    }

    fn press_paste_keys(&self) {
        let Some(keys) = &self.keys else {
            return;
        };
        let (modifiers, key) = self.config.paste_keys.keysyms();
        if keys.press(modifiers, key) {
            hooks::note("pasted");
        } else {
            log("the paste keys could not be pressed");
        }
    }

    fn change(&self, preference: Preference) {
        let Ok(settings) = self.engine.settings() else {
            return;
        };
        if let Err(error) = self.engine.update_settings(preference.applied(&settings)) {
            log(&format!("the setting was not saved: {error}"));
            return;
        }
        match preference {
            Preference::Language(language) => {
                let strings = Strings::for_language(language, self.chinese);
                self.strings.set(strings);
                self.popup.set_strings(strings);
                self.show_rows();
            }
            Preference::Shortcut(_) => self.grab_shortcut(),
            _ => {}
        }
    }

    /// Grabs the shortcut of the settings, or Ctrl+Alt+V when another app holds it, and says so.
    fn grab_shortcut(&self) {
        let wanted = self
            .engine
            .settings()
            .ok()
            .and_then(|settings| HotKey::parse(&settings.history_shortcut))
            .unwrap_or(FALLBACK_SHORTCUT);
        if self.shortcut.grab(Purpose::History, wanted) {
            hooks::note(&format!("shortcut {}", wanted.label()));
            return;
        }
        let strings = self.strings.get();
        let notice = if wanted != FALLBACK_SHORTCUT
            && self.shortcut.grab(Purpose::History, FALLBACK_SHORTCUT)
        {
            hooks::note(&format!("shortcut {}", FALLBACK_SHORTCUT.label()));
            strings.shortcut_taken_notice(&wanted.label(), &FALLBACK_SHORTCUT.label())
        } else {
            strings.no_shortcut.to_owned()
        };
        log(&notice);
        dialogs::show(
            &self.application,
            strings.app_name,
            &notice,
            &[strings.ok],
            |_| {},
        );
    }

    /// Grabs the screenshot shortcut of the settings, or Ctrl+Alt+A when it is taken or is still
    /// the macOS default (as on Windows). The tray menu takes screenshots either way, so only the
    /// log says when neither could be grabbed.
    fn grab_capture_shortcut(&self) {
        let wanted = self
            .engine
            .settings()
            .ok()
            .map_or(FALLBACK_CAPTURE_SHORTCUT, |settings| {
                capture_shortcut(&settings.capture_shortcut)
            });
        let grabbed = [wanted, FALLBACK_CAPTURE_SHORTCUT]
            .into_iter()
            .find(|key| self.shortcut.grab(Purpose::Capture, *key));
        match grabbed {
            Some(key) => hooks::note(&format!("capture shortcut {}", key.label())),
            None => log("the screenshot shortcut is used by another app; use the tray menu"),
        }
    }

    fn ask_to_clear(self: &Rc<Self>) {
        let strings = self.strings.get();
        let weak = Rc::downgrade(self);
        dialogs::show(
            &self.application,
            strings.app_name,
            strings.clear_question,
            &[strings.clear, strings.cancel],
            move |choice| {
                if choice != 0 {
                    return;
                }
                with(&weak, |app| {
                    if let Err(message) = history::clear(&app.engine) {
                        log(&message);
                    }
                    if let Some(history) = app.history.borrow_mut().as_mut() {
                        history.refresh();
                    }
                    app.show_rows();
                });
            },
        );
    }

    fn autostart_file(&self) -> std::path::PathBuf {
        self.dirs.autostart.join(autostart::FILE_NAME)
    }

    fn starts_at_login(&self) -> bool {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        std::fs::read_to_string(self.autostart_file())
            .is_ok_and(|contents| autostart::starts(&contents, &exe.to_string_lossy()))
    }

    fn toggle_start_at_login(&self) {
        let file = self.autostart_file();
        let result = if self.starts_at_login() {
            std::fs::remove_file(&file)
        } else {
            std::env::current_exe().and_then(|exe| {
                std::fs::create_dir_all(&self.dirs.autostart)?;
                let entry = autostart::entry(&exe.to_string_lossy(), "Clipboard history");
                std::fs::write(&file, entry)
            })
        };
        if let Err(error) = result {
            log(&format!("{}: {error}", file.display()));
        }
    }

    fn menu_state(&self) -> MenuState {
        let settings = self.engine.settings().ok();
        MenuState {
            strings: self.strings.get(),
            paused: self
                .engine
                .pause_status(now_ms())
                .is_ok_and(|status| status.paused),
            start_at_login: self.starts_at_login(),
            sync: self.sync_menu_state(settings.as_ref()),
            settings,
        }
    }

    fn update_tray(&self) {
        if let Some(tray) = self.tray.borrow().as_ref() {
            tray.update(&self.menu_state());
        }
    }
}

/// Runs `action` on the app while it exists.
fn with(weak: &Weak<App>, action: impl FnOnce(&Rc<App>)) {
    if let Some(app) = weak.upgrade() {
        action(&app);
    }
}

/// Handles the other threads' events on the main thread, in order.
fn listen(app: &Rc<App>, receiver: Receiver<Event>) {
    let weak = Rc::downgrade(app);
    glib::spawn_future_local(async move {
        while let Ok(event) = receiver.recv().await {
            let Some(app) = weak.upgrade() else {
                break;
            };
            app.handle(event);
        }
    });
}

/// Lets the core expire sensitive items and end timed pauses.
fn start_ticks(app: &Rc<App>) {
    let weak = Rc::downgrade(app);
    glib::timeout_add_seconds_local(TICK_SECONDS, move || {
        let Some(app) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if let Err(error) = app.engine.tick(now_ms()) {
            log(&format!("the core's timers failed: {error}"));
        }
        glib::ControlFlow::Continue
    });
}

fn open_engine(data: &Path) -> Result<Arc<SupercyEngine>, SupercyError> {
    let path = data.to_string_lossy().into_owned();
    SupercyEngine::open(path, Arc::new(SecretServiceKeystore), now_ms())
}

/// The shell's preferences; the file is written with the defaults when there is none.
fn load_config(folder: &Path) -> Config {
    let file = folder.join(config::FILE_NAME);
    if let Ok(text) = std::fs::read_to_string(&file) {
        return Config::parse(&text);
    }
    if let Err(error) = std::fs::write(&file, config::template()) {
        log(&format!("{}: {error}", file.display()));
    }
    Config::default()
}
