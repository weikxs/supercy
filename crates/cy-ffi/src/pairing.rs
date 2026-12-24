//! Pairing through the engine: opening a window and joining one (design 03, section 2).
//!
//! One pairing at a time. Opening a window on a device that is not paired yet founds a group for
//! it, kept only if the pairing succeeds; the group handed to the window carries the current tag
//! key (`Group::with_tag_key`). Joining gives the device a new identity and the group. Either
//! side then sets up sync, approves the networks it is on, and starts sync when it is switched
//! on. Events reach the shell's [`PairingObserver`]; the check code is answered with
//! `confirm_pairing`.

use std::sync::Arc;

use cy_link::flow::pair_open::OpenerHost;
use cy_link::group::is_valid_device_name;
use cy_link::identity::full_fingerprint;
use cy_link::invite::PAIR_CODE_DIGITS;
use cy_link::lan::announce::{Announcement, window_label};
use cy_link::window::{WINDOW_WAIT_DEFAULT_MS, WINDOW_WAIT_MAX_MS, WINDOW_WAIT_MIN_MS};
use cy_link::{Group, Identity, PairInvite, PairOpener, Platform, run_pair_window};
use cy_platform::{Clock, SystemClock};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use zeroize::Zeroizing;

use crate::devices::is_removed;
use crate::pairing_flow::{OpenerEnd, forward_opener_events, run_join};
use crate::runtime::{PairingTask, lock};
use crate::sync::{SyncCore, copy_identity};
use crate::{PairingEvent, PairingInvite, PairingObserver, SupercyEngine, SupercyError};

/// Opener events waiting for the shell.
const EVENT_QUEUE: usize = 8;
/// How long the last opener events may take to reach the shell after the window closed.
const FORWARD_LINGER: std::time::Duration = std::time::Duration::from_secs(1);

/// The identity and group a window offers, and the founding pair when this device founds a group.
type Opening = (Identity, Group, Option<(Identity, Group)>);

fn invalid_name() -> SupercyError {
    SupercyError::InvalidDevice {
        message: "a device name has 1 to 32 characters and no control characters".into(),
    }
}

fn link_error(error: &cy_link::LinkError) -> SupercyError {
    SupercyError::NoNetwork {
        message: error.to_string(),
    }
}

/// How long the window stays open: the default for 0, else within one to five minutes.
fn window_wait_ms(wait_seconds: u32) -> u64 {
    if wait_seconds == 0 {
        return WINDOW_WAIT_DEFAULT_MS;
    }
    (u64::from(wait_seconds) * 1000).clamp(WINDOW_WAIT_MIN_MS, WINDOW_WAIT_MAX_MS)
}

/// What the input to `join_pairing` is.
pub(crate) enum JoinInput {
    /// A scanned QR code.
    Qr(Zeroizing<String>),
    /// A typed code (digits only).
    Code(Zeroizing<String>),
}

fn join_input(text: &str) -> Result<JoinInput, SupercyError> {
    let text = text.trim();
    if text.starts_with("supercy-pair:") {
        // Checked again when joining, against this device's networks.
        PairInvite::parse(text).map_err(|error| SupercyError::InvalidInvite {
            message: error.to_string(),
        })?;
        return Ok(JoinInput::Qr(Zeroizing::new(text.to_owned())));
    }
    let digits: Zeroizing<String> = Zeroizing::new(
        text.chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .collect(),
    );
    let expected = usize::try_from(PAIR_CODE_DIGITS).unwrap_or(usize::MAX);
    if digits.len() != expected || !digits.chars().all(|c| c.is_ascii_digit()) {
        return Err(SupercyError::InvalidInvite {
            message: "the pairing code has 8 digits".into(),
        });
    }
    Ok(JoinInput::Code(digits))
}

impl SyncCore {
    /// Reserves the pairing slot and runs `task` in it; when it ends, the slot is freed and then
    /// the shell hears how it ended (so it may pair again at once).
    fn start_pairing<F>(
        &self,
        observer: Arc<dyn PairingObserver>,
        task: F,
    ) -> Result<(), SupercyError>
    where
        F: std::future::Future<Output = PairingEvent> + Send + 'static,
    {
        let handle = self.hub.handle()?;
        let mut slot = lock(&self.hub.pairing);
        let id = self.hub.next_id();
        let core = self.clone();
        let task = handle.spawn(async move {
            let last = task.await;
            core.pairing_ended(id);
            observer.pairing_event(last);
        });
        *slot = Some(PairingTask { id, task });
        Ok(())
    }

    /// Frees the pairing slot, then (on a thread of its own, since this may run on the runtime)
    /// starts sync if it should run now and shuts the runtime down if nothing runs.
    fn pairing_ended(&self, id: u64) {
        {
            let mut slot = lock(&self.hub.pairing);
            if slot.as_ref().is_some_and(|pairing| pairing.id == id) {
                *slot = None;
            }
        }
        lock(&self.hub.answer).take();
        let core = self.clone();
        std::thread::spawn(move || {
            // A failure to start shows in sync's state.
            let _ = core.reconcile();
        });
    }

    fn check_idle(&self) -> Result<(), SupercyError> {
        if lock(&self.hub.pairing).is_some() {
            return Err(SupercyError::PairingBusy {
                message: "another pairing is in progress; finish or cancel it first".into(),
            });
        }
        Ok(())
    }

    /// The identity and group the window offers, and the founding pair when this device founds a
    /// group now.
    fn opening_group(&self, name: &str, now: u64) -> Result<Opening, SupercyError> {
        let engine = self.engine()?;
        if let (Some(identity), Some(group), Some(ring)) = (
            engine.sync_identity(),
            engine.sync_group(),
            engine.tag_keys(),
        ) {
            if is_removed(&engine) {
                return Err(SupercyError::InvalidDevice {
                    message: "this device was removed from its group; leave sync first".into(),
                });
            }
            // A quarantined device may not admit others (`Group::admit` refuses it too).
            if !group.members().is_member(identity.device_id()) {
                return Err(SupercyError::InvalidDevice {
                    message: "this device waits for another device of the group to confirm it"
                        .into(),
                });
            }
            let group = group.with_tag_key(ring.current_key());
            return Ok((copy_identity(identity, &group)?, group, None));
        }
        let (group, identity) =
            Group::found(Platform::current(), name, now).map_err(crate::sync::group_error)?;
        let offered = copy_identity(&identity, &group)?;
        Ok((offered, group.clone(), Some((identity, group))))
    }
}

#[uniffi::export]
#[allow(
    clippy::needless_pass_by_value,
    reason = "UniFFI hands over owned values"
)]
impl SupercyEngine {
    /// Opens a pairing window for `wait_seconds` (0 for two minutes; one to five minutes),
    /// listening and announcing until a device pairs or it closes. Show the invite's QR code and
    /// code; `observer` hears what happens.
    ///
    /// # Errors
    ///
    /// `InvalidDevice` for a bad name or a removed device; `PairingBusy`; `NoNetwork` when no
    /// usable local network is up; `Sync` from a callback; `Internal`.
    pub fn open_pairing_window(
        &self,
        device_name: String,
        wait_seconds: u32,
        observer: Arc<dyn PairingObserver>,
    ) -> Result<PairingInvite, SupercyError> {
        if !is_valid_device_name(&device_name) {
            return Err(invalid_name());
        }
        let core = self.core();
        let _control = lock(&core.hub.control);
        core.check_idle()?;
        let now = SystemClock.now_ms();
        let (identity, offered, founding) = core.opening_group(&device_name, now)?;
        let transport = core.hub.transport();
        let wait_ms = window_wait_ms(wait_seconds);
        let own_fingerprint = full_fingerprint(identity.device_id());
        let opener = PairOpener::new(identity, &device_name, wait_ms, transport.pair_timers)
            .map_err(|error| SupercyError::Sync {
                message: error.to_string(),
            })?;
        let announcement = Announcement {
            remaining_s: u32::try_from(wait_ms / 1000).unwrap_or(u32::MAX),
            window_random: opener.window_random(),
        };
        let pair = transport.pair.clone();
        // Only the cards the shell reported, as for sync (Windows leaves out public networks).
        let networks = lock(&core.hub.networks).clone();
        let listened = core
            .hub
            .block_on(async move { pair.open(&announcement, &networks).await })
            .and_then(|result| result.map_err(|error| link_error(&error)));
        // Opening made the runtime: without a window it goes again.
        let listening = match listened {
            Ok(listening) => listening,
            Err(error) => {
                core.hub.release_if_idle();
                return Err(error);
            }
        };
        let invite = PairInvite {
            addrs: listening.addrs.iter().map(|card| card.addr).collect(),
            port: listening.port,
            short_fingerprint: opener.short_fingerprint(),
            window_random: opener.window_random(),
            secret: Zeroizing::new(*opener.secret()),
        };
        let shown = PairingInvite {
            qr_text: invite.encode().as_str().to_owned(),
            code: opener.code().to_owned(),
            short_fingerprint: opener.short_fingerprint(),
            window_label: window_label(&opener.window_random()),
            expires_at_ms: now.saturating_add(wait_ms),
        };
        let host = opener_host(&core, offered);
        let (events, queue) = mpsc::channel(EVENT_QUEUE);
        let end = OpenerEnd {
            core: core.clone(),
            founding,
        };
        let shell = Arc::clone(&observer);
        core.start_pairing(observer, async move {
            let forward = tokio::spawn(forward_opener_events(
                end.core.clone(),
                queue,
                shell,
                own_fingerprint,
            ));
            let outcome = run_pair_window(opener, listening.acceptor, host, events).await;
            // The window's senders are gone: the last events reach the shell before the outcome.
            let _ = tokio::time::timeout(FORWARD_LINGER, forward).await;
            end.finish(outcome).await
        })?;
        Ok(shown)
    }

    /// Joins the pairing window of another device with its QR code's text or its 8-digit code.
    /// With a typed code, `window` picks the windows found with that label (`PairingWindowInfo::label`,
    /// as the opening device shows it); each is tried in turn.
    /// Returns at once; `observer` hears what happens.
    ///
    /// # Errors
    ///
    /// `InvalidDevice` for a bad name; `AlreadyPaired` when this device is in a group;
    /// `PairingBusy`; `InvalidInvite` for text that is neither; `Sync` from a callback;
    /// `Internal`.
    pub fn join_pairing(
        &self,
        device_name: String,
        code_or_qr: String,
        window: Option<String>,
        observer: Arc<dyn PairingObserver>,
    ) -> Result<(), SupercyError> {
        if !is_valid_device_name(&device_name) {
            return Err(invalid_name());
        }
        let input = join_input(&code_or_qr)?;
        let core = self.core();
        let _control = lock(&core.hub.control);
        core.check_idle()?;
        if core.engine()?.is_sync_set_up() {
            return Err(SupercyError::AlreadyPaired {
                message: "this device is already paired; leave sync to join another group".into(),
            });
        }
        let (task_core, shell) = (core.clone(), Arc::clone(&observer));
        core.start_pairing(observer, async move {
            run_join(task_core, device_name, input, window, shell).await
        })
    }

    /// Answers the check code: `true` when it matches the other screen.
    ///
    /// # Errors
    ///
    /// `NoPairing` when no check code is waiting for an answer.
    pub fn confirm_pairing(&self, matches: bool) -> Result<(), SupercyError> {
        let answer = lock(&self.core().hub.answer).take();
        let Some(answer) = answer else {
            return Err(SupercyError::NoPairing {
                message: "no pairing is waiting for an answer".into(),
            });
        };
        // The pairing may have ended meanwhile; then there is nobody to tell.
        let _ = answer.send(matches);
        Ok(())
    }

    /// Cancels the pairing in progress, if any: the window stops listening and announcing.
    pub fn cancel_pairing(&self) {
        let core = self.core();
        let pairing = lock(&core.hub.pairing).take();
        lock(&core.hub.answer).take();
        if let Some(pairing) = pairing {
            pairing.task.abort();
        }
        if Handle::try_current().is_err() {
            let _control = lock(&core.hub.control);
            core.hub.release_if_idle();
        }
    }
}

/// The group the window hands out: the engine's, with the current tag key, or the one founded
/// for this window.
fn opener_host(core: &SyncCore, founded: Group) -> OpenerHost {
    let engine = Arc::downgrade(&core.engine);
    OpenerHost {
        group: Arc::new(move || {
            let current = engine.upgrade().and_then(|engine| {
                let engine = lock(&engine);
                let ring = engine.tag_keys()?;
                engine
                    .sync_group()
                    .map(|group| group.with_tag_key(ring.current_key()))
            });
            current.unwrap_or_else(|| founded.clone())
        }),
        wall: Arc::new(|| SystemClock.now_ms()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_stay_between_one_and_five_minutes() {
        assert_eq!(window_wait_ms(0), WINDOW_WAIT_DEFAULT_MS);
        assert_eq!(window_wait_ms(1), WINDOW_WAIT_MIN_MS);
        assert_eq!(window_wait_ms(180), 180_000);
        assert_eq!(window_wait_ms(u32::MAX), WINDOW_WAIT_MAX_MS);
    }

    #[test]
    fn join_input_takes_codes_and_qr_texts() {
        assert!(matches!(join_input(" 1234-5678 "), Ok(JoinInput::Code(_))));
        assert!(join_input("1234").is_err());
        assert!(join_input("abcdefgh").is_err());
        assert!(matches!(
            join_input("supercy-pair:9?p=1"),
            Err(SupercyError::InvalidInvite { .. })
        ));
    }
}
