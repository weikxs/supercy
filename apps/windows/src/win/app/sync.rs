//! What the app does for sync: the observers' notes, the Sync menu, the devices and pairing
//! windows, writing received items to the clipboard, and the network watch.
//!
//! The core's observers run on its threads; they only queue notes (`sync::notes`) and post
//! `WM_SYNC_NOTE`. Everything here runs on the window thread, so it may start and stop sync.

use std::sync::Arc;

use cy_ffi::{Settings, SyncKeyProblem, SyncState, SyncStatus};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, KillTimer, SetTimer};

use super::{App, CLASS};
use crate::paste;
use crate::sync::devices::{is_valid_name, suggested_name, this_name};
use crate::sync::fill;
use crate::sync::menu::{SyncItem, SyncMenuState, status_with_key, tooltip};
use crate::sync::notes::{
    Inbox, Note, PairingNotes, SyncNotes, joined_text, newest_added, paused_text, removed_text,
};
use crate::sync::pairing::{Pairing, Role};
use crate::sync::qr::Modules;
use crate::text::wide;
use crate::win::clipboard;
use crate::win::consts::{
    BN_CLICKED, GWLP_USERDATA, IDCANCEL, IDOK, LBN_DBLCLK, LBN_SELCHANGE, WM_CLOSE, WM_COMMAND,
    WM_NETWORK_CHANGED, WM_SYNC_NOTE, WM_TIMER,
};
use crate::win::sync::devices::{self as devices_ids, DevicesWindow};
use crate::win::sync::networks::NetworkWatch;
use crate::win::sync::pairing::{self as pairing_ids, PairingWindow};
use crate::win::sync::{computer_name, inbox};
use crate::win::system::now_ms;
use crate::win::tray;

/// The pairing window's countdown timer, on the app window.
pub(super) const PAIRING_TIMER: usize = 5;
/// Waits for network changes to settle before looking at the networks again.
pub(super) const NETWORK_TIMER: usize = 6;
const PAIRING_TICK_MS: u32 = 1_000;
pub(super) const NETWORK_SETTLE_MS: u32 = 1_500;
/// The newest items looked at to find the newest received one.
const RECENT_ITEMS: u32 = 50;

/// A question asked once the handler returned (a message box runs its own message loop).
pub(super) enum Ask {
    /// Remove the device with this id, named so.
    Remove { id: String, label: String },
    /// Leave sync on this PC.
    Leave,
    /// Forget every approved network.
    ForgetNetworks,
}

/// Sync's part of the app.
pub(super) struct SyncUi {
    inbox: Arc<Inbox>,
    devices: Option<DevicesWindow>,
    pairing: Option<(PairingWindow, Pairing)>,
    /// The number of the current pairing; notes of other pairings are ignored.
    pairing_number: u64,
    /// The last tray notice opens the devices window when clicked.
    notice_opens_devices: bool,
    networks: Option<NetworkWatch>,
    /// The key problem last shown, so its notice is given once when it appears.
    key_problem: Option<SyncKeyProblem>,
    pub(super) asks: Vec<Ask>,
}

impl SyncUi {
    /// Sync's part for the app window `window` (nothing runs before `App::start_sync`).
    pub(super) fn new(window: HWND) -> Self {
        Self {
            inbox: inbox(window),
            devices: None,
            pairing: None,
            pairing_number: 0,
            notice_opens_devices: false,
            networks: None,
            key_problem: None,
            asks: Vec::new(),
        }
    }

    /// The window a question about the devices belongs to.
    pub(super) fn devices_window(&self) -> Option<HWND> {
        self.devices.as_ref().map(DevicesWindow::window)
    }

    fn is_devices(&self, window: HWND) -> bool {
        self.devices
            .as_ref()
            .is_some_and(|devices| devices.is(window))
    }

    fn is_pairing(&self, window: HWND) -> bool {
        self.pairing
            .as_ref()
            .is_some_and(|(pairing, _)| pairing.is(window))
    }
}

impl App {
    /// Listens to sync and starts telling it about the networks.
    pub(super) fn start_sync(&mut self) {
        self.engine
            .set_sync_observer(Arc::new(SyncNotes(Arc::clone(&self.sync.inbox))));
        self.sync.networks = Some(NetworkWatch::start(self.window, Arc::clone(&self.engine)));
        if let Ok(status) = self.engine.sync_status() {
            self.show_sync_state(status);
        }
    }

    /// Stops listening, cancels a pairing and closes the sync windows (on Quit).
    pub(super) fn stop_sync(&mut self) {
        self.engine.clear_sync_observer();
        self.close_pairing();
        self.sync.devices = None;
        self.sync.networks = None;
    }

    /// A message for sync's windows or timers; `None` when it is not one.
    pub(super) fn on_sync_message(
        &mut self,
        window: HWND,
        message: u32,
        wparam: usize,
    ) -> Option<()> {
        let (id, code) = (wparam & 0xFFFF, (wparam >> 16) as u32 & 0xFFFF);
        match message {
            WM_SYNC_NOTE => self.take_sync_notes(),
            WM_NETWORK_CHANGED => {
                // SAFETY: our own timer on our window; setting it again restarts the wait.
                unsafe { SetTimer(self.window, NETWORK_TIMER, NETWORK_SETTLE_MS, None) };
            }
            WM_TIMER if wparam == NETWORK_TIMER => {
                // SAFETY: our own timer.
                unsafe { KillTimer(self.window, NETWORK_TIMER) };
                if let Some(networks) = &self.sync.networks {
                    networks.refresh();
                }
            }
            WM_TIMER if wparam == PAIRING_TIMER => {
                if let Some((window, pairing)) = &self.sync.pairing {
                    window.tick(pairing, now_ms(), self.strings);
                }
            }
            WM_COMMAND if self.sync.is_devices(window) => self.devices_command(id, code),
            WM_COMMAND if self.sync.is_pairing(window) => self.pairing_command(id, code),
            WM_CLOSE if self.sync.is_devices(window) => self.sync.devices = None,
            WM_CLOSE if self.sync.is_pairing(window) => self.close_pairing(),
            _ => return None,
        }
        Some(())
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

    /// An entry of the Sync menu.
    pub(super) fn sync_menu(&mut self, item: SyncItem) {
        let settings = self.engine.settings().ok();
        let done = match item {
            SyncItem::Enabled => {
                let on = settings.is_some_and(|settings| settings.sync_enabled);
                self.engine.set_sync_enabled(!on).map(|_| ())
            }
            SyncItem::Paused => {
                let paused = settings.is_some_and(|settings| settings.sync_paused);
                self.engine.set_sync_paused(!paused).map(|_| ())
            }
            SyncItem::ThisNetwork => {
                let networks = self.engine.networks().unwrap_or_default();
                if crate::sync::menu::on_this_network(&networks) {
                    self.engine.forget_current_networks().map(|_| ())
                } else {
                    self.engine.approve_current_networks().map(|_| ())
                }
            }
            SyncItem::ForgetNetworks => {
                self.sync.asks.push(Ask::ForgetNetworks);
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
            self.notify(error.to_string(), true);
        }
    }

    /// The text of a question.
    pub(super) fn ask_text(&self, ask: &Ask) -> String {
        let sync = &self.strings.sync;
        match ask {
            Ask::Remove { label, .. } => fill(sync.ask_remove, &[label]),
            Ask::Leave => sync.ask_leave.to_owned(),
            Ask::ForgetNetworks => sync.ask_forget_networks.to_owned(),
        }
    }

    /// Does what was asked, after the person said yes.
    pub(super) fn answer(&mut self, ask: Ask) {
        let done = match ask {
            Ask::Remove { id, .. } => self.engine.remove_device(id),
            Ask::Leave => self.engine.leave_sync(),
            Ask::ForgetNetworks => self.engine.forget_all_networks().map(|_| ()),
        };
        if let Err(error) = done {
            self.notify(error.to_string(), true);
        }
        self.refresh_devices(false);
    }

    /// A click on the tray notice: the devices window for a new or paused device.
    pub(super) fn notice_clicked(&mut self) {
        if std::mem::take(&mut self.sync.notice_opens_devices) {
            self.open_devices();
        }
    }

    /// Acts on what sync and the pairing reported since the last time.
    fn take_sync_notes(&mut self) {
        let mut devices_changed = false;
        // The history is read again once for the whole batch, not once per received note.
        let mut history_changed = false;
        for note in self.sync.inbox.take() {
            match note {
                Note::Received {
                    added,
                    write_to_clipboard,
                    ..
                } => {
                    history_changed = true;
                    if write_to_clipboard {
                        self.write_received(&added);
                    }
                    devices_changed = true;
                }
                Note::MemberJoined(device) => {
                    let text = joined_text(&device, &self.strings.sync);
                    self.tray_notice(self.strings.sync.joined_title, &text);
                    devices_changed = true;
                }
                Note::Removed(names) => {
                    let text = removed_text(&names, &self.strings.sync);
                    self.notify(text, false);
                    devices_changed = true;
                }
                Note::PeerPaused(device, reason) => {
                    let text = paused_text(&device, reason, &self.strings.sync);
                    self.tray_notice(self.strings.sync.paused_title, &text);
                    devices_changed = true;
                }
                Note::DevicesChanged => devices_changed = true,
                Note::StateChanged(status) => {
                    self.show_sync_state(status);
                    devices_changed = true;
                }
                Note::Pairing { pairing, event } => {
                    if pairing == self.sync.pairing_number
                        && let Some((_, state)) = self.sync.pairing.as_mut()
                    {
                        state.event(event);
                        self.render_pairing();
                    }
                }
            }
        }
        if history_changed {
            if let Some(history) = self.history.as_mut() {
                history.refresh();
            }
            self.refill();
        }
        if devices_changed {
            self.refresh_devices(false);
        }
    }

    /// A notice from the tray icon that opens the devices window when clicked (T9).
    fn tray_notice(&mut self, title: &str, text: &str) {
        self.sync.notice_opens_devices = true;
        tray::notice(self.window, title, text, true);
    }

    /// Shows sync's state, and a key problem while there is one, in the tray tooltip (the menu
    /// and the devices window read them when they open). Used-up keys are also told once in a
    /// notice, as the devices must be paired again.
    fn show_sync_state(&mut self, status: SyncStatus) {
        let problem = self.engine.sync_key_problem();
        tray::set_tip(
            self.window,
            &tooltip(self.strings.app_name, status, problem, &self.strings.sync),
        );
        let appeared = problem != self.sync.key_problem;
        self.sync.key_problem = problem;
        if appeared && problem == Some(SyncKeyProblem::Exhausted) {
            let sync = &self.strings.sync;
            let (title, text) = (sync.key_exhausted_title, sync.key_exhausted_notice);
            self.tray_notice(title, text);
        }
    }

    /// Writes the newest received item to the clipboard as Supercy's own write (not recorded or
    /// sent again), marked transient so Windows keeps it out of the clipboard history, off the
    /// cloud clipboard and away from other clipboard monitors (M3, T13).
    fn write_received(&mut self, added: &[String]) {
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
        // Supercy's own write: the clipboard change it causes is not recorded.
        clipboard::write(self.window, &outputs);
    }

    /// Opens the devices window, or brings it to the front.
    fn open_devices(&mut self) {
        if let Some(devices) = &self.sync.devices {
            devices.focus();
            return;
        }
        let class = wide(CLASS);
        let app = self.app_pointer();
        self.sync.devices = DevicesWindow::open(&class, app, self.strings);
        self.refresh_devices(true);
    }

    /// Shows the devices and the deleted items again; `with_name` fills in this PC's name.
    fn refresh_devices(&mut self, with_name: bool) {
        if self.sync.devices.is_none() {
            return;
        }
        let devices = self.engine.sync_devices().unwrap_or_default();
        let hidden = self.engine.recently_hidden().unwrap_or_default();
        let settings = self.engine.settings().ok();
        let problem = self.engine.sync_key_problem();
        let status = self
            .engine
            .sync_status()
            .map(|status| status_with_key(status, problem, " · ", &self.strings.sync))
            .unwrap_or_default();
        let name = with_name.then(|| this_name(&devices).unwrap_or_default());
        let strings = self.strings;
        if let Some(window) = self.sync.devices.as_mut() {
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
    }

    /// A click or a selection in the devices window.
    fn devices_command(&mut self, id: usize, code: u32) {
        let Some(window) = self.sync.devices.as_ref() else {
            return;
        };
        let selected = window.selected_device().cloned();
        let now = now_ms();
        let done = match (id, code) {
            (devices_ids::DEVICE_LIST | devices_ids::DELETED_LIST, LBN_SELCHANGE) => {
                window.update_actions();
                Ok(())
            }
            (devices_ids::CONFIRM, BN_CLICKED) => selected.map_or(Ok(()), |device| {
                self.engine.confirm_device(device.device_id)
            }),
            (devices_ids::RESUME, BN_CLICKED) => {
                selected.map_or(Ok(()), |device| self.engine.resume_device(device.device_id))
            }
            (devices_ids::REMOVE, BN_CLICKED) => {
                if let Some(device) = selected.filter(|device| !device.is_this_device) {
                    let label = crate::sync::devices::label(&device, &self.strings.sync);
                    self.sync.asks.push(Ask::Remove {
                        id: device.device_id,
                        label,
                    });
                }
                Ok(())
            }
            (devices_ids::RENAME, BN_CLICKED) => {
                let name = window.name_text();
                if is_valid_name(&name) {
                    self.engine.rename_this_device(name)
                } else {
                    self.notify(self.strings.sync.invalid_name.to_owned(), true);
                    Ok(())
                }
            }
            (devices_ids::RESTORE, BN_CLICKED) => {
                let item = window
                    .selected_hidden()
                    .map(|hidden| hidden.item.id.clone());
                let restored = item.map_or(Ok(()), |id| self.engine.restore_hidden(id, now));
                if let Some(history) = self.history.as_mut() {
                    history.refresh();
                }
                self.refill();
                restored
            }
            (devices_ids::WRITE_BACK | devices_ids::CLEAR_EVERYWHERE, BN_CLICKED) => {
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
            (devices_ids::LEAVE, BN_CLICKED) => {
                self.sync.asks.push(Ask::Leave);
                Ok(())
            }
            (devices_ids::CLOSE | IDCANCEL, _) => {
                self.sync.devices = None;
                return;
            }
            _ => return,
        };
        if let Err(error) = done {
            self.notify(error.to_string(), true);
        }
        if code == BN_CLICKED {
            self.refresh_devices(id == devices_ids::RENAME);
        }
    }

    /// Opens the pairing window for `role`, or brings the open one to the front.
    fn open_pairing(&mut self, role: Role) {
        if let Some((window, _)) = &self.sync.pairing {
            window.focus();
            return;
        }
        let devices = self.engine.sync_devices().unwrap_or_default();
        let name = this_name(&devices)
            .unwrap_or_else(|| suggested_name(&computer_name(), self.strings.sync.default_name));
        let class = wide(CLASS);
        let app = self.app_pointer();
        let Some(window) = PairingWindow::open(&class, app, role, &name, self.strings) else {
            return;
        };
        self.sync.pairing = Some((window, Pairing::new(role)));
        // SAFETY: our own timer on our window.
        unsafe { SetTimer(self.window, PAIRING_TIMER, PAIRING_TICK_MS, None) };
        self.render_pairing();
    }

    /// Closes the pairing window, cancelling a pairing in progress; its late notes are ignored.
    fn close_pairing(&mut self) {
        if let Some((_, pairing)) = self.sync.pairing.take()
            && pairing.is_running()
        {
            self.engine.cancel_pairing();
        }
        self.sync.pairing_number += 1;
        // SAFETY: our own timer; killing one that is not running does nothing.
        unsafe { KillTimer(self.window, PAIRING_TIMER) };
    }

    /// Shows where the pairing stands.
    fn render_pairing(&mut self) {
        let sync_off = self
            .engine
            .sync_status()
            .is_ok_and(|status| status.state == SyncState::Off);
        let strings = self.strings;
        if let Some((window, pairing)) = self.sync.pairing.as_mut() {
            window.render(pairing, now_ms(), sync_off, strings);
        }
    }

    /// A click in the pairing window.
    fn pairing_command(&mut self, id: usize, code: u32) {
        let done = match (id, code) {
            (pairing_ids::START | IDOK, _) | (pairing_ids::WINDOWS, LBN_DBLCLK) => {
                self.start_pairing();
                Ok(())
            }
            (pairing_ids::MATCH | pairing_ids::DIFFER, BN_CLICKED) => {
                let matches = id == pairing_ids::MATCH;
                let answered = self.engine.confirm_pairing(matches);
                if let Some((_, pairing)) = self.sync.pairing.as_mut() {
                    pairing.answered();
                }
                answered
            }
            (pairing_ids::TURN_ON, BN_CLICKED) => self.engine.set_sync_enabled(true).map(|_| ()),
            (pairing_ids::CANCEL | IDCANCEL, _) => {
                self.close_pairing();
                return;
            }
            _ => return,
        };
        if let Err(error) = done {
            self.notify(error.to_string(), true);
        }
        self.render_pairing();
    }

    /// Opens the pairing window (adding) or joins with the code typed (joining).
    fn start_pairing(&mut self) {
        let Some((window, pairing)) = self.sync.pairing.as_ref() else {
            return;
        };
        if !pairing.controls().can_start {
            return;
        }
        let name = window.name_text().trim().to_owned();
        if !is_valid_name(&name) {
            self.notify(self.strings.sync.invalid_name.to_owned(), true);
            return;
        }
        let role = pairing.role();
        let code = window.code_text();
        let chosen = window
            .chosen_row()
            .and_then(|row| pairing.chosen_window(row));
        self.sync.pairing_number += 1;
        let observer = Arc::new(PairingNotes {
            inbox: Arc::clone(&self.sync.inbox),
            pairing: self.sync.pairing_number,
        });
        let started = match role {
            Role::Add => self.engine.open_pairing_window(name, 0, observer).map(Some),
            Role::Join => self
                .engine
                .join_pairing(name, code, chosen, observer)
                .map(|()| None),
        };
        let Some((window, pairing)) = self.sync.pairing.as_mut() else {
            return;
        };
        match started {
            Ok(Some(invite)) => {
                pairing.opened(&invite);
                window.set_qr(Modules::encode(&invite.qr_text).as_ref());
            }
            Ok(None) => pairing.joining(),
            Err(error) => {
                pairing.failed();
                self.notify(error.to_string(), true);
            }
        }
    }

    /// The pointer the app's windows keep to reach the app (see `run`).
    fn app_pointer(&self) -> isize {
        // SAFETY: plain read of our own window's pointer, set in `run`.
        unsafe { GetWindowLongPtrW(self.window, GWLP_USERDATA) }
    }
}
