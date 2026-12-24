//! What the app does for sync: the observers' notes, the Sync menu, the devices and pairing
//! windows, writing received items to the clipboard, the network watch and the notices.
//!
//! The core's observers run on its threads; they only queue notes (`sync::notes`) and send
//! [`Event::SyncNote`] to the main thread. Everything here runs on the main thread, so it may
//! start and stop sync.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use async_channel::Sender;
use cy_ffi::{PairingEvent, Settings, SyncState};
use gtk4::prelude::*;
use gtk4::{gio, glib};

use super::{App, with};
use crate::paste;
use crate::sync::devices::{is_valid_name, label, suggested_name, this_name};
use crate::sync::fill;
use crate::sync::menu::{SyncItem, SyncMenuState, on_this_network};
use crate::sync::notes::{
    Inbox, Note, PairingNotes, SyncNotes, joined_text, newest_added, paused_text, removed_text,
};
use crate::sync::pairing::{Pairing, Role, Stage};
use crate::sync::qr::Modules;
use crate::x11::sync::devices::{DevicesCommand, DevicesWindow};
use crate::x11::sync::networks::NetworkWatch;
use crate::x11::sync::pairing::{PairingCommand, PairingWindow};
use crate::x11::{Event, clipboard, dialogs, hooks, log, now_ms};

/// How often the pairing window's countdown is updated.
const PAIRING_TICK: Duration = Duration::from_secs(1);
/// The newest items looked at to find the newest received one.
const RECENT_ITEMS: u32 = 50;
/// The application action a notice opens the devices window with.
const DEVICES_ACTION: &str = "sync-devices";
/// The id of sync's notices (a new one replaces the last).
const NOTICE_ID: &str = "sync";
/// How often the test hooks look for the other instance's invite, and how many times.
const INVITE_POLL: Duration = Duration::from_millis(200);
const INVITE_TRIES: u32 = 600;

/// A question asked before something that cannot be undone.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ask {
    /// Remove the device with this id, named so.
    Remove { id: String, label: String },
    /// Leave sync on this computer.
    Leave,
    /// Forget every approved network.
    ForgetNetworks,
    /// Switch sync on (from the tray, which any client of the session bus can click).
    SyncOn,
    /// Approve the networks this computer is on now (from the tray, likewise).
    ApproveNetworks,
}

/// Sync's part of the app.
pub(super) struct SyncUi {
    inbox: Arc<Inbox>,
    devices: RefCell<Option<DevicesWindow>>,
    pairing: RefCell<Option<(PairingWindow, Pairing)>>,
    /// The number of the current pairing; notes of other pairings are ignored.
    pairing_number: Cell<u64>,
    /// Counts the pairing windows opened; a countdown stops when its window is gone.
    pairing_windows: Cell<u64>,
    networks: RefCell<Option<NetworkWatch>>,
}

impl SyncUi {
    /// Sync's part; its notes wake the main thread through `events`.
    pub(super) fn new(events: Sender<Event>) -> Self {
        Self {
            inbox: Inbox::new(Box::new(move || {
                let _ = events.try_send(Event::SyncNote);
            })),
            devices: RefCell::new(None),
            pairing: RefCell::new(None),
            pairing_number: Cell::new(0),
            pairing_windows: Cell::new(0),
            networks: RefCell::new(None),
        }
    }
}

impl App {
    /// Listens to sync, starts telling it about the networks, and lets a notice open the
    /// devices window.
    pub(super) fn start_sync(self: &Rc<Self>) {
        self.engine
            .set_sync_observer(Arc::new(SyncNotes(Arc::clone(&self.sync.inbox))));
        *self.sync.networks.borrow_mut() = Some(NetworkWatch::start(Arc::clone(&self.engine)));
        let action = gio::SimpleAction::new(DEVICES_ACTION, None);
        let weak = Rc::downgrade(self);
        action.connect_activate(move |_, _| with(&weak, App::open_devices));
        self.application.add_action(&action);
        self.begin_test_pairing(0);
    }

    /// Stops listening, cancels a pairing and closes the sync windows (on Quit).
    pub(super) fn stop_sync(&self) {
        self.engine.clear_sync_observer();
        self.close_pairing();
        if let Some(window) = self.sync.devices.borrow_mut().take() {
            window.destroy();
        }
        *self.sync.networks.borrow_mut() = None;
    }

    /// What the Sync menu needs to know; `None` when sync's state cannot be read.
    pub(super) fn sync_menu_state(&self, settings: Option<&Settings>) -> Option<SyncMenuState> {
        let status = self.engine.sync_status().ok()?;
        Some(SyncMenuState {
            status,
            enabled: settings.is_some_and(|settings| settings.sync_enabled),
            paused: settings.is_some_and(|settings| settings.sync_paused),
            networks: self.engine.networks().unwrap_or_default(),
            key_problem: self.engine.sync_key_problem(),
        })
    }

    /// An entry of the Sync menu. Switching sync on and approving a network ask first: any
    /// client of the session bus can click the tray's entries, so only a yes in the dialog does
    /// them.
    pub(super) fn sync_menu(self: &Rc<Self>, item: SyncItem) {
        let settings = self.engine.settings().ok();
        let done = match item {
            SyncItem::Enabled => {
                if settings.is_some_and(|settings| settings.sync_enabled) {
                    self.engine.set_sync_enabled(false).map(|_| ())
                } else {
                    self.ask(Ask::SyncOn);
                    Ok(())
                }
            }
            SyncItem::Paused => {
                let paused = settings.is_some_and(|settings| settings.sync_paused);
                self.engine.set_sync_paused(!paused).map(|_| ())
            }
            SyncItem::ThisNetwork => {
                let networks = self.engine.networks().unwrap_or_default();
                if on_this_network(&networks) {
                    self.engine.forget_current_networks().map(|_| ())
                } else {
                    self.ask(Ask::ApproveNetworks);
                    Ok(())
                }
            }
            SyncItem::ForgetNetworks => {
                self.ask(Ask::ForgetNetworks);
                Ok(())
            }
            SyncItem::Add => {
                self.open_pairing(Role::Add);
                Ok(())
            }
            SyncItem::Join => {
                self.open_pairing(Role::Join);
                Ok(())
            }
            SyncItem::Devices => {
                self.open_devices();
                Ok(())
            }
        };
        if let Err(error) = done {
            self.sync_error(&error.to_string());
        }
    }

    /// Acts on what sync and the pairing reported since the last time.
    pub(super) fn take_sync_notes(self: &Rc<Self>) {
        let mut devices_changed = false;
        // The history is read again once for the whole batch, not once per received note.
        let mut history_changed = false;
        let mut state_changed = false;
        for note in self.sync.inbox.take() {
            match note {
                Note::Received {
                    added,
                    write_to_clipboard,
                    ..
                } => {
                    hooks::note(&format!("received {}", added.len()));
                    history_changed = true;
                    if write_to_clipboard {
                        self.write_received(&added);
                    }
                    devices_changed = true;
                }
                Note::MemberJoined(device) => {
                    let strings = &self.strings.get().sync;
                    self.notice(strings.joined_title, &joined_text(&device, strings));
                    devices_changed = true;
                }
                Note::Removed(names) => {
                    let text = removed_text(&names, &self.strings.get().sync);
                    self.message(&text);
                    devices_changed = true;
                }
                Note::PeerPaused(device, reason) => {
                    let strings = &self.strings.get().sync;
                    self.notice(strings.paused_title, &paused_text(&device, reason, strings));
                    devices_changed = true;
                }
                Note::DevicesChanged => devices_changed = true,
                Note::StateChanged(status) => {
                    hooks::note(&format!("sync {:?} {}", status.state, status.connected));
                    state_changed = true;
                    devices_changed = true;
                }
                Note::Pairing { pairing, event } => self.pairing_event(pairing, event),
            }
        }
        if history_changed {
            if let Some(history) = self.history.borrow_mut().as_mut() {
                history.refresh();
            }
            self.show_rows();
        }
        if devices_changed {
            self.refresh_devices(false);
        }
        if state_changed {
            self.update_tray();
        }
    }

    fn pairing_event(self: &Rc<Self>, number: u64, event: PairingEvent) {
        if number != self.sync.pairing_number.get() {
            return;
        }
        let stage = {
            let mut open = self.sync.pairing.borrow_mut();
            let Some((_, pairing)) = open.as_mut() else {
                return;
            };
            pairing.event(event);
            pairing.stage().clone()
        };
        self.render_pairing();
        if hooks::sync_test().is_some() {
            self.test_pairing_step(&stage);
        }
    }

    /// A notice that opens the devices window when clicked (T9).
    fn notice(&self, title: &str, text: &str) {
        hooks::note("notice");
        let notification = gio::Notification::new(title);
        notification.set_body(Some(text));
        notification.set_default_action(&format!("app.{DEVICES_ACTION}"));
        self.application
            .send_notification(Some(NOTICE_ID), &notification);
    }

    /// A message with an OK button.
    fn message(&self, text: &str) {
        let strings = self.strings.get();
        dialogs::show(
            &self.application,
            strings.app_name,
            text,
            &[strings.ok],
            |_| {},
        );
    }

    /// An error from the core, shown and logged.
    fn sync_error(&self, text: &str) {
        log(&format!("sync: {text}"));
        hooks::note("sync-error");
        self.message(text);
    }

    /// Asks before doing `ask`; does it when the person agrees.
    fn ask(self: &Rc<Self>, ask: Ask) {
        let strings = self.strings.get();
        let sync = &strings.sync;
        let text = match &ask {
            Ask::Remove { label, .. } => fill(sync.ask_remove, &[label]),
            Ask::Leave => sync.ask_leave.to_owned(),
            Ask::ForgetNetworks => sync.ask_forget_networks.to_owned(),
            Ask::SyncOn => sync.ask_sync_on.to_owned(),
            Ask::ApproveNetworks => sync.ask_this_network.to_owned(),
        };
        let weak = Rc::downgrade(self);
        dialogs::show(
            &self.application,
            strings.app_name,
            &text,
            &[strings.ok, strings.cancel],
            move |choice| {
                if choice == 0 {
                    let ask = ask.clone();
                    with(&weak, |app| app.answer(ask));
                }
            },
        );
    }

    /// Does what was asked, after the person said yes.
    fn answer(&self, ask: Ask) {
        let done = match ask {
            Ask::Remove { id, .. } => self.engine.remove_device(id),
            Ask::Leave => self.engine.leave_sync(),
            Ask::ForgetNetworks => self.engine.forget_all_networks().map(|_| ()),
            Ask::SyncOn => self.engine.set_sync_enabled(true).map(|_| ()),
            Ask::ApproveNetworks => self.engine.approve_current_networks().map(|_| ()),
        };
        if let Err(error) = done {
            self.sync_error(&error.to_string());
        }
        self.refresh_devices(false);
        self.update_tray();
    }

    /// Writes the newest received item to the clipboard as Supercy's own write (not recorded or
    /// sent again), with the hint that keeps it out of other clipboard managers (M3, T13).
    fn write_received(&self, added: &[String]) {
        let listed = self.engine.list(None, 0, RECENT_ITEMS).unwrap_or_default();
        let Some(id) = newest_added(added, &listed) else {
            return;
        };
        let Ok(representations) = self.engine.payload(id) else {
            return;
        };
        let mut outputs = paste::outputs(&representations, false);
        if outputs.is_empty() {
            return;
        }
        outputs.extend(paste::transient_markers());
        let written = clipboard::write(&outputs);
        hooks::note(if written {
            "wrote received"
        } else {
            "write-failed"
        });
    }

    /// Opens the devices window, or brings it to the front.
    fn open_devices(self: &Rc<Self>) {
        if let Some(window) = self.sync.devices.borrow().as_ref() {
            window.present();
            return;
        }
        let weak = Rc::downgrade(self);
        let on_command: Rc<dyn Fn(DevicesCommand)> = Rc::new(move |command| {
            with(&weak, |app| app.devices_command(command));
        });
        let window = DevicesWindow::open(&self.application, self.strings.get(), &on_command);
        *self.sync.devices.borrow_mut() = Some(window);
        self.refresh_devices(true);
    }

    /// Shows the devices and the deleted items again; `with_name` fills in this computer's name.
    fn refresh_devices(&self, with_name: bool) {
        let Some(window) = self.sync.devices.borrow().clone() else {
            return;
        };
        let strings = self.strings.get();
        let devices = self.engine.sync_devices().unwrap_or_default();
        let hidden = self.engine.recently_hidden().unwrap_or_default();
        let settings = self.engine.settings().ok();
        let status = self
            .engine
            .sync_status()
            .map(|status| crate::sync::menu::status_line(status, &strings.sync))
            .unwrap_or_default();
        let name = with_name.then(|| this_name(&devices).unwrap_or_default());
        window.show(
            &status,
            devices,
            hidden,
            settings.as_ref(),
            name.as_deref(),
            now_ms(),
            strings,
        );
    }

    /// A click in the devices window.
    fn devices_command(self: &Rc<Self>, command: DevicesCommand) {
        let Some(window) = self.sync.devices.borrow().clone() else {
            return;
        };
        let strings = self.strings.get();
        let done = match command {
            DevicesCommand::Confirm => window.selected_device().map_or(Ok(()), |device| {
                self.engine.confirm_device(device.device_id)
            }),
            DevicesCommand::Resume => window
                .selected_device()
                .map_or(Ok(()), |device| self.engine.resume_device(device.device_id)),
            DevicesCommand::Remove => {
                if let Some(device) = window
                    .selected_device()
                    .filter(|device| !device.is_this_device)
                {
                    let label = label(&device, &strings.sync);
                    self.ask(Ask::Remove {
                        id: device.device_id,
                        label,
                    });
                }
                Ok(())
            }
            DevicesCommand::Rename => {
                let name = window.name_text();
                if is_valid_name(&name) {
                    self.engine.rename_this_device(name)
                } else {
                    self.message(strings.sync.invalid_name);
                    Ok(())
                }
            }
            DevicesCommand::Restore => {
                let item = window.selected_hidden().map(|hidden| hidden.item.id);
                let restored = item.map_or(Ok(()), |id| self.engine.restore_hidden(id, now_ms()));
                if let Some(history) = self.history.borrow_mut().as_mut() {
                    history.refresh();
                }
                self.show_rows();
                restored
            }
            DevicesCommand::Settings => {
                let (writes_back, clears) = (window.writes_back(), window.clears_everywhere());
                self.engine.settings().and_then(|settings| {
                    self.engine
                        .update_settings(Settings {
                            sync_write_to_clipboard: writes_back,
                            sync_clear: clears,
                            ..settings
                        })
                        .map(|_| ())
                })
            }
            DevicesCommand::Leave => {
                self.ask(Ask::Leave);
                Ok(())
            }
            DevicesCommand::Close => {
                if let Some(window) = self.sync.devices.borrow_mut().take() {
                    window.destroy();
                }
                return;
            }
        };
        if let Err(error) = done {
            self.sync_error(&error.to_string());
        }
        self.refresh_devices(command == DevicesCommand::Rename);
    }

    /// Opens the pairing window for `role`, or brings the open one to the front.
    fn open_pairing(self: &Rc<Self>, role: Role) {
        if let Some((window, _)) = self.sync.pairing.borrow().as_ref() {
            window.present();
            return;
        }
        let strings = self.strings.get();
        let devices = self.engine.sync_devices().unwrap_or_default();
        let name = this_name(&devices)
            .unwrap_or_else(|| suggested_name(&glib::host_name(), strings.sync.default_name));
        let weak = Rc::downgrade(self);
        let on_command: Rc<dyn Fn(PairingCommand)> = Rc::new(move |command| {
            with(&weak, |app| app.pairing_command(command));
        });
        let window = PairingWindow::open(&self.application, role, &name, strings, &on_command);
        *self.sync.pairing.borrow_mut() = Some((window, Pairing::new(role)));
        let opened = self.sync.pairing_windows.get() + 1;
        self.sync.pairing_windows.set(opened);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(PAIRING_TICK, move || {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if app.sync.pairing_windows.get() != opened {
                return glib::ControlFlow::Break;
            }
            match app.sync.pairing.borrow().as_ref() {
                Some((window, pairing)) => {
                    window.tick(pairing, now_ms(), app.strings.get());
                    glib::ControlFlow::Continue
                }
                None => glib::ControlFlow::Break,
            }
        });
        self.render_pairing();
    }

    /// Closes the pairing window, cancelling a pairing in progress; its late notes are ignored.
    fn close_pairing(&self) {
        let open = self.sync.pairing.borrow_mut().take();
        if let Some((window, pairing)) = open {
            if pairing.is_running() {
                self.engine.cancel_pairing();
            }
            window.destroy();
        }
        self.sync
            .pairing_number
            .set(self.sync.pairing_number.get() + 1);
        self.sync
            .pairing_windows
            .set(self.sync.pairing_windows.get() + 1);
    }

    /// Shows where the pairing stands.
    fn render_pairing(&self) {
        let sync_off = self
            .engine
            .sync_status()
            .is_ok_and(|status| status.state == SyncState::Off);
        if let Some((window, pairing)) = self.sync.pairing.borrow().as_ref() {
            window.render(pairing, now_ms(), sync_off, self.strings.get());
        }
    }

    /// A click in the pairing window.
    fn pairing_command(self: &Rc<Self>, command: PairingCommand) {
        let done = match command {
            PairingCommand::Start => {
                self.start_pairing();
                Ok(())
            }
            PairingCommand::Match | PairingCommand::Differ => {
                let answered = self
                    .engine
                    .confirm_pairing(command == PairingCommand::Match);
                if let Some((_, pairing)) = self.sync.pairing.borrow_mut().as_mut() {
                    pairing.answered();
                }
                answered
            }
            PairingCommand::TurnOn => self.engine.set_sync_enabled(true).map(|_| ()),
            PairingCommand::Cancel => {
                self.close_pairing();
                return;
            }
        };
        if let Err(error) = done {
            self.sync_error(&error.to_string());
        }
        self.render_pairing();
        self.update_tray();
    }

    /// Opens the pairing window (adding) or joins with the code typed (joining).
    fn start_pairing(&self) {
        let (name, code, chosen, role) = {
            let open = self.sync.pairing.borrow();
            let Some((window, pairing)) = open.as_ref() else {
                return;
            };
            if !pairing.controls().can_start {
                return;
            }
            let chosen = window
                .chosen_row()
                .and_then(|row| pairing.chosen_window(row));
            (
                window.name_text().trim().to_owned(),
                window.code_text().trim().to_owned(),
                chosen,
                pairing.role(),
            )
        };
        if !is_valid_name(&name) {
            self.message(self.strings.get().sync.invalid_name);
            return;
        }
        let number = self.sync.pairing_number.get() + 1;
        self.sync.pairing_number.set(number);
        let observer = Arc::new(PairingNotes {
            inbox: Arc::clone(&self.sync.inbox),
            pairing: number,
        });
        let started = match role {
            Role::Add => self.engine.open_pairing_window(name, 0, observer).map(Some),
            Role::Join => self
                .engine
                .join_pairing(name, code, chosen, observer)
                .map(|()| None),
        };
        let failed = {
            let mut open = self.sync.pairing.borrow_mut();
            let Some((window, pairing)) = open.as_mut() else {
                return;
            };
            match started {
                Ok(Some(invite)) => {
                    pairing.opened(&invite);
                    window.set_qr(Modules::encode(&invite.qr_text).as_ref());
                    if let Some(test) = hooks::sync_test().filter(|test| test.add) {
                        hooks::hand_over(&test, &invite.qr_text);
                    }
                    None
                }
                Ok(None) => {
                    pairing.joining();
                    None
                }
                Err(error) => {
                    pairing.failed();
                    Some(error.to_string())
                }
            }
        };
        if let Some(error) = failed {
            self.sync_error(&error);
        }
        self.render_pairing();
    }

    /// The smoke test's pairing: opens the window, or waits for the other instance's invite and
    /// joins with it (only with `SUPERCY_TEST_SYNC`, in builds with the test hooks).
    fn begin_test_pairing(self: &Rc<Self>, tries: u32) {
        let Some(test) = hooks::sync_test() else {
            return;
        };
        if test.add {
            self.open_pairing(Role::Add);
            self.type_test_pairing("Smoke Add", None);
            self.start_pairing();
            return;
        }
        if let Ok(invite) = std::fs::read_to_string(&test.file) {
            self.open_pairing(Role::Join);
            self.type_test_pairing("Smoke Join", Some(invite.trim()));
            self.start_pairing();
            return;
        }
        if tries >= INVITE_TRIES {
            hooks::note("no-invite");
            return;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(INVITE_POLL, move || {
            with(&weak, |app| app.begin_test_pairing(tries + 1));
        });
    }

    fn type_test_pairing(&self, name: &str, code: Option<&str>) {
        if let Some((window, _)) = self.sync.pairing.borrow().as_ref() {
            window.set_name(name);
            if let Some(code) = code {
                window.set_code(code);
            }
        }
    }

    /// The smoke test answers the check code by itself, then switches sync and writing to the
    /// clipboard on once paired.
    fn test_pairing_step(self: &Rc<Self>, stage: &Stage) {
        match stage {
            Stage::Confirming { check_code, .. } => {
                hooks::note(&format!("check {check_code}"));
                self.pairing_command(PairingCommand::Match);
            }
            Stage::Paired(_) => {
                hooks::note("paired");
                let switched = self.engine.settings().and_then(|settings| {
                    self.engine
                        .update_settings(Settings {
                            sync_write_to_clipboard: true,
                            ..settings
                        })
                        .map(|_| ())
                });
                let enabled = switched.and_then(|()| self.engine.set_sync_enabled(true));
                match enabled {
                    Ok(status) => hooks::note(&format!("sync-on {:?}", status.state)),
                    Err(error) => self.sync_error(&error.to_string()),
                }
                self.update_tray();
            }
            Stage::Closed(reason) => hooks::note(&format!("pairing-closed {reason:?}")),
            _ => {}
        }
    }
}
