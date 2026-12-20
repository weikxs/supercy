//! The callbacks the shell implements for sync and pairing.
//!
//! They are called on the sync runtime's threads, never while the engine is locked, so they may
//! read from the engine (`list`, `sync_devices`, `sync_status`). They must return quickly and must
//! not call the methods that start or stop sync or pairing (those answer `Sync` when called from
//! a callback): hand the work to the main thread instead.

use crate::{PairingEvent, PeerPauseReason, SyncDevice, SyncStatus};

/// Told about what sync does (design 03, section 6; T9).
#[uniffi::export(with_foreign)]
pub trait SyncObserver: Send + Sync {
    /// Items arrived from another device (`added`) or changed, were hidden or shown again
    /// (`changed`): refresh the history. Received items are only added to the history; when
    /// `write_to_clipboard` is set (the setting is on and new items arrived), the shell writes the
    /// newest of `added` to the system clipboard, marked as transient, and not again for updates.
    fn items_received(&self, added: Vec<String>, changed: Vec<String>, write_to_clipboard: bool);

    /// A device joined the group: notify the person with its name and short fingerprint, and
    /// offer to open the devices page to remove it (T9).
    fn member_joined(&self, device: SyncDevice);

    /// Another device removed this one from the group (`removed_by` names it, or its id when it
    /// has no name). Sync stopped; leaving sync lets this device pair again.
    fn this_device_removed(&self, removed_by: Vec<String>);

    /// This device paused sync with `device` (it deleted or pushed out too much at once); the
    /// devices page offers to resume it.
    fn peer_paused(&self, device: SyncDevice, reason: PeerPauseReason);

    /// The members, their names, or who is online changed: refresh the devices page.
    fn devices_changed(&self);

    /// Sync's state changed.
    fn sync_state_changed(&self, status: SyncStatus);
}

/// Told about one pairing, from opening or joining until it closes.
#[uniffi::export(with_foreign)]
pub trait PairingObserver: Send + Sync {
    /// The next step of the pairing.
    fn pairing_event(&self, event: PairingEvent);
}
