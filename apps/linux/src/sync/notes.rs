//! What sync and pairing tell the shell, carried from the core's threads to the window thread.
//!
//! The core calls its observers on its own threads and they must return quickly without starting
//! or stopping sync. So the observers here only queue a note and wake the window thread (the
//! shell posts itself a message); the window thread takes the notes and acts on them.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cy_ffi::{
    ItemSummary, PairingEvent, PairingObserver, PeerPauseReason, SyncDevice, SyncObserver,
    SyncStatus,
};

use super::devices::{label, pause_reason};
use super::fill;
use crate::strings::SyncStrings;

/// Something sync or a pairing reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// Items arrived or changed; with `write_to_clipboard`, the newest of `added` goes to the
    /// clipboard.
    Received {
        /// New items.
        added: Vec<String>,
        /// Items changed, hidden or shown again.
        changed: Vec<String>,
        /// The newest added item is to be written to the clipboard.
        write_to_clipboard: bool,
    },
    /// A device joined the group (T9).
    MemberJoined(SyncDevice),
    /// Another device removed this one; the names of those that did.
    Removed(Vec<String>),
    /// Sync with a device was paused here, and why.
    PeerPaused(SyncDevice, PeerPauseReason),
    /// The devices, their names or who is online changed.
    DevicesChanged,
    /// Sync's state changed.
    StateChanged(SyncStatus),
    /// A step of the pairing numbered `pairing` (notes of an earlier pairing are left alone).
    Pairing {
        /// Which pairing.
        pairing: u64,
        /// What happened.
        event: PairingEvent,
    },
}

/// The notes waiting for the window thread, and how to wake it.
pub struct Inbox {
    notes: Mutex<VecDeque<Note>>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Inbox {
    /// An empty inbox; `wake` asks the window thread to take the notes (called from any thread).
    #[must_use]
    pub fn new(wake: Box<dyn Fn() + Send + Sync>) -> Arc<Self> {
        Arc::new(Self {
            notes: Mutex::new(VecDeque::new()),
            wake,
        })
    }

    fn notes(&self) -> MutexGuard<'_, VecDeque<Note>> {
        self.notes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues `note`, waking the window thread when the queue was empty (a wake for the earlier
    /// notes is already on its way otherwise).
    pub fn push(&self, note: Note) {
        let was_empty = {
            let mut notes = self.notes();
            let was_empty = notes.is_empty();
            notes.push_back(note);
            was_empty
        };
        if was_empty {
            (self.wake)();
        }
    }

    /// Takes every waiting note, oldest first.
    #[must_use]
    pub fn take(&self) -> Vec<Note> {
        self.notes().drain(..).collect()
    }
}

/// The sync observer: queues what sync reports.
pub struct SyncNotes(pub Arc<Inbox>);

impl SyncObserver for SyncNotes {
    fn items_received(&self, added: Vec<String>, changed: Vec<String>, write_to_clipboard: bool) {
        self.0.push(Note::Received {
            added,
            changed,
            write_to_clipboard,
        });
    }

    fn member_joined(&self, device: SyncDevice) {
        self.0.push(Note::MemberJoined(device));
    }

    fn this_device_removed(&self, removed_by: Vec<String>) {
        self.0.push(Note::Removed(removed_by));
    }

    fn peer_paused(&self, device: SyncDevice, reason: PeerPauseReason) {
        self.0.push(Note::PeerPaused(device, reason));
    }

    fn devices_changed(&self) {
        self.0.push(Note::DevicesChanged);
    }

    fn sync_state_changed(&self, status: SyncStatus) {
        self.0.push(Note::StateChanged(status));
    }
}

/// The observer of one pairing: queues its steps with its number.
pub struct PairingNotes {
    /// Where the notes go.
    pub inbox: Arc<Inbox>,
    /// The pairing's number.
    pub pairing: u64,
}

impl PairingObserver for PairingNotes {
    fn pairing_event(&self, event: PairingEvent) {
        self.inbox.push(Note::Pairing {
            pairing: self.pairing,
            event,
        });
    }
}

/// The notice for a device that joined: its name and short fingerprint (T9).
#[must_use]
pub fn joined_text(device: &SyncDevice, strings: &SyncStrings) -> String {
    let name = device.name.as_deref().unwrap_or(strings.unnamed);
    fill(strings.joined_notice, &[name, &device.short_fingerprint])
}

/// The message for this computer being removed, naming who removed it.
#[must_use]
pub fn removed_text(removed_by: &[String], strings: &SyncStrings) -> String {
    let names = if removed_by.is_empty() {
        strings.another_device.to_owned()
    } else {
        removed_by.join(", ")
    };
    fill(strings.removed_notice, &[&names])
}

/// The notice for a device sync paused with, and why.
#[must_use]
pub fn paused_text(device: &SyncDevice, reason: PeerPauseReason, strings: &SyncStrings) -> String {
    fill(
        strings.paused_notice,
        &[&label(device, strings), pause_reason(reason, strings)],
    )
}

/// The newest of the `added` items, by when they were last used as `listed` shows them (the
/// history's newest items); the last of `added` when none of them is listed.
#[must_use]
pub fn newest_added(added: &[String], listed: &[ItemSummary]) -> Option<String> {
    listed
        .iter()
        .filter(|item| added.contains(&item.id))
        .max_by_key(|item| item.last_used_ms)
        .map(|item| item.id.clone())
        .or_else(|| added.last().cloned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::Strings;
    use crate::sync::devices::tests::device;
    use cy_ffi::{ItemKind, Language, SyncState};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn english() -> &'static SyncStrings {
        &Strings::for_language(Language::English, false).sync
    }

    fn counting() -> (Arc<Inbox>, Arc<AtomicUsize>) {
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&wakes);
        let inbox = Inbox::new(Box::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }));
        (inbox, wakes)
    }

    #[test]
    fn observers_queue_notes_and_wake_once_per_batch() {
        let (inbox, wakes) = counting();
        let sync = SyncNotes(Arc::clone(&inbox));
        sync.items_received(vec!["a".into()], vec![], true);
        sync.member_joined(device(Some("Demo"), "1A2B"));
        sync.this_device_removed(vec!["Demo".into()]);
        sync.peer_paused(device(None, "C3D4"), PeerPauseReason::ManyDeletes);
        sync.devices_changed();
        let status = SyncStatus {
            state: SyncState::Running,
            connected: 1,
        };
        sync.sync_state_changed(status);
        let pairing = PairingNotes {
            inbox: Arc::clone(&inbox),
            pairing: 7,
        };
        pairing.pairing_event(PairingEvent::PeerConnected);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        let notes = inbox.take();
        assert_eq!(notes.len(), 7);
        assert_eq!(
            notes[0],
            Note::Received {
                added: vec!["a".into()],
                changed: vec![],
                write_to_clipboard: true
            }
        );
        assert_eq!(notes[5], Note::StateChanged(status));
        assert_eq!(
            notes[6],
            Note::Pairing {
                pairing: 7,
                event: PairingEvent::PeerConnected
            }
        );
        assert!(inbox.take().is_empty());
        sync.devices_changed();
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn notices_name_the_device_and_its_fingerprint() {
        let strings = english();
        assert_eq!(
            joined_text(&device(Some("Demo Laptop"), "1A2B"), strings),
            "New device joined: Demo Laptop · 1A2B. Not yours? Click to open Devices and remove it."
        );
        assert!(joined_text(&device(None, "1A2B"), strings).contains("Unnamed device · 1A2B"));
        assert!(removed_text(&["Demo Laptop".into()], strings).starts_with("Demo Laptop removed"));
        assert!(removed_text(&[], strings).starts_with("another device removed"));
        assert_eq!(
            paused_text(
                &device(Some("Demo Phone"), "C3D4"),
                PeerPauseReason::EvictsLocalHistory,
                strings
            ),
            "Sync with Demo Phone · C3D4 is paused: its items pushed this computer's history out. Click to open Devices and resume it."
        );
    }

    fn item(id: &str, last_used_ms: u64) -> ItemSummary {
        ItemSummary {
            id: id.into(),
            kind: ItemKind::Text,
            preview: String::new(),
            pinned: false,
            last_used_ms,
            first_copied_ms: last_used_ms,
            source_bundle_id: None,
            source_name: None,
            image_width: None,
            image_height: None,
            size_bytes: 0,
            sensitive_until_ms: None,
            truncated: false,
            copy_count: 1,
            pin_key: None,
            matches: Vec::new(),
        }
    }

    #[test]
    fn the_newest_added_item_is_written_back() {
        let listed = [item("old", 1), item("new", 3), item("local", 9)];
        let added = ["old".to_owned(), "new".to_owned()];
        assert_eq!(newest_added(&added, &listed), Some("new".into()));
        assert_eq!(
            newest_added(&["x".into(), "y".into()], &listed),
            Some("y".into())
        );
        assert_eq!(newest_added(&[], &listed), None);
    }
}
