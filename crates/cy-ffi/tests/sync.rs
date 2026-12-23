//! Pairing and sync through the FFI, the way the shells use it: whole engines on loopback with
//! in-process directories instead of mDNS, observers implemented by the "shell".

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    reason = "test helpers fail loudly, like the tests themselves"
)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cy_ffi::{
    ClipEntry, ClipboardSnapshot, IngestOutcome, Keystore, KeystoreError, MemoryNetwork,
    NetworkObservation, PairingCloseReason, PairingEvent, PairingObserver, PeerPauseReason,
    SupercyEngine, SupercyError, SyncDevice, SyncObserver, SyncState, SyncStatus,
};

const WAIT: Duration = Duration::from_secs(30);

#[derive(Default)]
struct DemoKeychain(Mutex<HashMap<String, Vec<u8>>>);

impl Keystore for DemoKeychain {
    fn read(&self, account: String) -> Result<Option<Vec<u8>>, KeystoreError> {
        Ok(self.0.lock().unwrap().get(&account).cloned())
    }

    fn write(&self, account: String, secret: Vec<u8>) -> Result<(), KeystoreError> {
        self.0.lock().unwrap().insert(account, secret);
        Ok(())
    }

    fn delete(&self, account: String) -> Result<(), KeystoreError> {
        self.0.lock().unwrap().remove(&account);
        Ok(())
    }
}

/// What the "shell" heard.
#[derive(Debug, Clone, PartialEq)]
enum Heard {
    Pairing(PairingEvent),
    Items {
        added: Vec<String>,
        changed: Vec<String>,
        write: bool,
    },
    Joined(SyncDevice),
    Removed(Vec<String>),
    Paused(String, PeerPauseReason),
    Devices,
    State(SyncStatus),
}

#[derive(Default)]
struct Shell(Mutex<Vec<Heard>>);

impl Shell {
    fn push(&self, heard: Heard) {
        self.0.lock().unwrap().push(heard);
    }

    fn heard(&self) -> Vec<Heard> {
        self.0.lock().unwrap().clone()
    }

    fn wait_for(&self, what: &str, test: impl Fn(&[Heard]) -> bool) {
        wait_until(what, || test(&self.heard()));
    }

    fn check_code(&self) -> Option<String> {
        self.heard().into_iter().find_map(|heard| match heard {
            Heard::Pairing(PairingEvent::ConfirmFingerprint { check_code, .. }) => Some(check_code),
            _ => None,
        })
    }

    fn has(&self, event: &PairingEvent) -> bool {
        self.heard().contains(&Heard::Pairing(event.clone()))
    }

    fn paired(&self) -> Option<SyncDevice> {
        self.heard().into_iter().find_map(|heard| match heard {
            Heard::Pairing(PairingEvent::Paired { device }) => Some(device),
            _ => None,
        })
    }
}

impl PairingObserver for Shell {
    fn pairing_event(&self, event: PairingEvent) {
        self.push(Heard::Pairing(event));
    }
}

impl SyncObserver for Shell {
    fn items_received(&self, added: Vec<String>, changed: Vec<String>, write_to_clipboard: bool) {
        self.push(Heard::Items {
            added,
            changed,
            write: write_to_clipboard,
        });
    }

    fn member_joined(&self, device: SyncDevice) {
        self.push(Heard::Joined(device));
    }

    fn this_device_removed(&self, removed_by: Vec<String>) {
        self.push(Heard::Removed(removed_by));
    }

    fn peer_paused(&self, device: SyncDevice, reason: PeerPauseReason) {
        self.push(Heard::Paused(device.device_id, reason));
    }

    fn devices_changed(&self) {
        self.push(Heard::Devices);
    }

    fn sync_state_changed(&self, status: SyncStatus) {
        self.push(Heard::State(status));
    }
}

fn wait_until(what: &str, test: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !test() {
        assert!(Instant::now() < deadline, "waited for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn now_ms() -> u64 {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

/// One demo device: an engine on the memory network, its directory and its shell.
struct Device {
    engine: Arc<SupercyEngine>,
    shell: Arc<Shell>,
    _dir: tempfile::TempDir,
}

fn device(network: &MemoryNetwork) -> Device {
    let dir = tempfile::tempdir().unwrap();
    let engine = SupercyEngine::open(
        dir.path().to_string_lossy().into_owned(),
        Arc::new(DemoKeychain::default()),
        now_ms(),
    )
    .unwrap();
    engine.use_memory_network(network);
    let shell = Arc::new(Shell::default());
    engine.set_sync_observer(shell.clone());
    let statuses = engine.set_networks(vec![home()]).unwrap();
    assert!(statuses[0].can_approve && !statuses[0].approved);
    Device {
        engine,
        shell,
        _dir: dir,
    }
}

/// The loopback card's network.
fn home() -> NetworkObservation {
    NetworkObservation {
        interface: "lo".into(),
        ssid: Some(b"Demo-Net".to_vec()),
        gateway_mac: Some(vec![2, 0, 0, 0, 0, 1]),
    }
}

fn copy(text: &str) -> ClipboardSnapshot {
    ClipboardSnapshot {
        entries: vec![ClipEntry {
            type_id: "public.utf8-plain-text".into(),
            data: Some(text.as_bytes().to_vec()),
            size: 0,
        }],
        front_app: None,
        captured_at_ms: now_ms(),
    }
}

/// `joiner` joins a window `opener` opens, both people confirming the check code.
fn pair(opener: &Device, joiner: &Device, joiner_name: &str) -> (SyncDevice, SyncDevice) {
    let (opening, joining) = (Arc::new(Shell::default()), Arc::new(Shell::default()));
    let invite = opener
        .engine
        .open_pairing_window("Demo Mac".into(), 0, opening.clone())
        .unwrap();
    assert!(invite.qr_text.starts_with("supercy-pair:"));
    assert!(invite.expires_at_ms > now_ms());
    joiner
        .engine
        .join_pairing(
            joiner_name.into(),
            invite.code.clone(),
            None,
            joining.clone(),
        )
        .unwrap();
    wait_until("both check codes", || {
        opening.check_code().is_some() && joining.check_code().is_some()
    });
    assert_eq!(opening.check_code(), joining.check_code());
    assert!(opening.has(&PairingEvent::PeerConnected));
    joiner.engine.confirm_pairing(true).unwrap();
    opener.engine.confirm_pairing(true).unwrap();
    wait_until("both paired", || {
        opening.paired().is_some() && joining.paired().is_some()
    });
    (opening.paired().unwrap(), joining.paired().unwrap())
}

fn state(device: &Device) -> SyncStatus {
    device.engine.sync_status().unwrap()
}

#[test]
fn engines_pair_sync_remove_and_stop_through_the_ffi() {
    let network = MemoryNetwork::new();
    let (mac, pc, laptop) = (device(&network), device(&network), device(&network));
    assert_eq!(state(&mac).state, SyncState::NotSetUp);

    // A wrong code is counted on the opening side and reported on the joining side.
    let (opening, joining) = (Arc::new(Shell::default()), Arc::new(Shell::default()));
    let invite = mac
        .engine
        .open_pairing_window("Demo Mac".into(), 60, opening.clone())
        .unwrap();
    let wrong = if invite.code == "00000000" {
        "11111111"
    } else {
        "00000000"
    };
    pc.engine
        .join_pairing("Demo PC".into(), wrong.into(), None, joining.clone())
        .unwrap();
    joining.wait_for("the wrong code", |heard| {
        heard.contains(&Heard::Pairing(PairingEvent::Closed {
            reason: PairingCloseReason::WrongCode,
        }))
    });
    opening.wait_for("the wrong code", |heard| {
        heard.contains(&Heard::Pairing(PairingEvent::WrongCode))
    });
    mac.engine.cancel_pairing();
    assert!(matches!(
        mac.engine.confirm_pairing(true),
        Err(SupercyError::NoPairing { .. })
    ));

    // Pairing founds the group on the opening side; both sides approve the network they paired on.
    let (pc_seen, mac_seen) = pair(&mac, &pc, "Demo PC");
    assert_eq!(pc_seen.name.as_deref(), Some("Demo PC"));
    assert_eq!(mac_seen.name.as_deref(), Some("Demo Mac"));
    assert!(!pc_seen.is_this_device && pc_seen.added_by_name.as_deref() == Some("Demo Mac"));
    for device in [&mac, &pc] {
        assert_eq!(state(device).state, SyncState::Off);
        assert!(device.engine.networks().unwrap()[0].approved);
        assert_eq!(device.engine.sync_devices().unwrap().len(), 2);
        wait_until("the runtime to go", || !device.engine.has_sync_runtime());
    }
    assert!(matches!(
        pc.engine
            .join_pairing("Demo PC".into(), invite.code, None, joining.clone()),
        Err(SupercyError::AlreadyPaired { .. })
    ));

    // Sync on: the two find each other; a copy on the Mac arrives on the PC.
    for device in [&mac, &pc] {
        assert_eq!(
            device.engine.set_sync_enabled(true).unwrap().state,
            SyncState::Running
        );
    }
    wait_until("a session", || {
        state(&mac).connected == 1 && state(&pc).connected == 1
    });
    let id = match mac
        .engine
        .ingest(copy("Hello from Supercy"))
        .unwrap()
        .outcome
    {
        IngestOutcome::Stored { id, .. } => id,
        other => panic!("expected Stored, got {other:?}"),
    };
    pc.shell.wait_for("the copy", |heard| {
        heard
            .iter()
            .any(|h| matches!(h, Heard::Items { added, write: false, .. } if added.contains(&id)))
    });
    let shown: Vec<String> = pc
        .engine
        .list(None, 0, 10)
        .unwrap()
        .into_iter()
        .map(|item| item.preview)
        .collect();
    assert_eq!(shown, vec!["Hello from Supercy".to_owned()]);
    assert!(
        pc.engine
            .sync_devices()
            .unwrap()
            .iter()
            .all(|d| d.is_this_device || d.online)
    );

    // A delete from the Mac hides the item on the PC, restorable there.
    assert!(mac.engine.delete(id.clone()).unwrap());
    wait_until("the item hidden", || {
        pc.engine.recently_hidden().unwrap().len() == 1
    });
    let hidden = pc.engine.recently_hidden().unwrap();
    assert_eq!(hidden[0].item.id, id);
    assert_eq!(hidden[0].deleted_by_name.as_deref(), Some("Demo Mac"));
    assert_eq!(pc.engine.hidden_count().unwrap(), 1);
    pc.engine.restore_hidden(id.clone(), now_ms()).unwrap();
    assert!(pc.engine.recently_hidden().unwrap().is_empty());
    assert_eq!(pc.engine.hidden_count().unwrap(), 0);

    // A third device paired by the Mac: every member hears of it (T9).
    let (laptop_seen, _) = pair(&mac, &laptop, "Demo Laptop");
    pc.shell.wait_for("the new member", |heard| {
        heard
            .iter()
            .any(|h| matches!(h, Heard::Joined(d) if d.device_id == laptop_seen.device_id))
    });
    assert!(mac.shell.heard().iter().any(
        |h| matches!(h, Heard::Joined(d) if d.short_fingerprint == laptop_seen.short_fingerprint)
    ));
    // (On loopback all three announce from one address, which a device refuses to follow when it
    // shows more than one hint (H2): the laptop stays without sessions here.)

    // Renaming and removing: other members hear of it; the removed device is told who removed
    // it, and stops.
    pc.engine.rename_this_device("Demo Desk".into()).unwrap();
    wait_until("the new name", || {
        mac.engine
            .sync_devices()
            .unwrap()
            .iter()
            .any(|d| d.name.as_deref() == Some("Demo Desk"))
    });
    mac.engine
        .remove_device(laptop_seen.device_id.clone())
        .unwrap();
    wait_until("the member gone", || {
        pc.engine.sync_devices().unwrap().len() == 2
    });
    laptop.engine.leave_sync().unwrap();
    assert_eq!(state(&laptop).state, SyncState::NotSetUp);
    mac.engine.remove_device(pc_seen.device_id.clone()).unwrap();
    pc.shell.wait_for("the removal", |heard| {
        heard.contains(&Heard::Removed(vec!["Demo Mac".into()]))
    });
    wait_until("the removed state", || {
        state(&pc).state == SyncState::Removed
    });
    pc.engine.leave_sync().unwrap();
    assert_eq!(state(&pc).state, SyncState::NotSetUp);
    assert_eq!(mac.engine.sync_devices().unwrap().len(), 1);

    // Pause and sync off: nothing listens any more and the runtime goes (T21, L3).
    assert_eq!(
        mac.engine.set_sync_paused(true).unwrap().state,
        SyncState::Paused
    );
    assert_eq!(mac.engine.sync_listening_port(), None);
    assert_eq!(
        mac.engine.set_sync_paused(false).unwrap().state,
        SyncState::Running
    );
    let port = mac.engine.sync_listening_port().unwrap();
    assert_eq!(
        mac.engine.set_sync_enabled(false).unwrap().state,
        SyncState::Off
    );
    assert_eq!(mac.engine.sync_listening_port(), None);
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
    wait_until("the runtime to go", || !mac.engine.has_sync_runtime());
    wait_until("no announcement", || network.announcements() == 0);
    assert!(
        mac.shell
            .heard()
            .iter()
            .any(|h| matches!(h, Heard::State(_)))
    );
}

#[test]
fn sync_errors_map_to_their_swift_cases() {
    let network = MemoryNetwork::new();
    let mac = device(&network);
    let shell = Arc::new(Shell::default());

    assert!(matches!(
        mac.engine.set_sync_enabled(true),
        Err(SupercyError::SyncNotSetUp { .. })
    ));
    assert!(matches!(
        mac.engine.rename_this_device("Demo Mac".into()),
        Err(SupercyError::SyncNotSetUp { .. })
    ));
    assert!(matches!(
        mac.engine.approve_current_networks(),
        Err(SupercyError::SyncNotSetUp { .. })
    ));
    assert!(matches!(
        mac.engine.forget_all_networks(),
        Err(SupercyError::SyncNotSetUp { .. })
    ));
    assert!(matches!(
        mac.engine.remove_device("abc".into()),
        Err(SupercyError::InvalidDevice { .. })
    ));
    assert!(matches!(
        mac.engine.confirm_pairing(false),
        Err(SupercyError::NoPairing { .. })
    ));
    assert!(matches!(
        mac.engine
            .join_pairing("Demo PC".into(), "12".into(), None, shell.clone()),
        Err(SupercyError::InvalidInvite { .. })
    ));
    let loopback = "supercy-pair:1?h=127.0.0.1&p=4000&f=ABCD&r=AAAAAAAAAAAAAAAAAAAAAAAAAA&s=AAAAAAAAAAAAAAAAAAAAAAAAAA";
    assert!(matches!(
        mac.engine
            .join_pairing("Demo PC".into(), loopback.into(), None, shell.clone()),
        Err(SupercyError::InvalidInvite { .. })
    ));
    assert!(matches!(
        mac.engine
            .open_pairing_window(String::new(), 0, shell.clone()),
        Err(SupercyError::InvalidDevice { .. })
    ));
    let bad = NetworkObservation {
        gateway_mac: Some(vec![1, 2]),
        ..home()
    };
    assert!(matches!(
        mac.engine.set_networks(vec![bad]),
        Err(SupercyError::InvalidNetwork { .. })
    ));
    assert!(mac.engine.recently_hidden().unwrap().is_empty());
    assert!(mac.engine.sync_devices().unwrap().is_empty());
    assert_eq!(
        mac.engine.set_sync_paused(false).unwrap().state,
        SyncState::NotSetUp
    );

    // One pairing at a time; cancelling closes the window and the runtime goes.
    mac.engine
        .open_pairing_window("Demo Mac".into(), 0, shell.clone())
        .unwrap();
    assert!(mac.engine.has_sync_runtime());
    assert!(matches!(
        mac.engine
            .open_pairing_window("Demo Mac".into(), 0, shell.clone()),
        Err(SupercyError::PairingBusy { .. })
    ));
    assert!(matches!(
        mac.engine
            .join_pairing("Demo Mac".into(), "12345678".into(), None, shell.clone()),
        Err(SupercyError::PairingBusy { .. })
    ));
    mac.engine.cancel_pairing();
    wait_until("the runtime to go", || !mac.engine.has_sync_runtime());
    mac.engine.clear_sync_observer();

    // A typed code with no window around: nobody answers.
    mac.engine
        .join_pairing("Demo Mac".into(), "1234 5678".into(), None, shell.clone())
        .unwrap();
    shell.wait_for("the end", |heard| {
        heard.contains(&Heard::Pairing(PairingEvent::Closed {
            reason: PairingCloseReason::Unreachable,
        }))
    });
}

#[test]
fn several_windows_ask_which_one() {
    let network = MemoryNetwork::new();
    let (mac, pc, laptop) = (device(&network), device(&network), device(&network));
    let quiet = Arc::new(Shell::default());
    let first = mac
        .engine
        .open_pairing_window("Demo Mac".into(), 0, quiet.clone())
        .unwrap();
    pc.engine
        .open_pairing_window("Demo PC".into(), 0, quiet.clone())
        .unwrap();
    let joining = Arc::new(Shell::default());

    laptop
        .engine
        .join_pairing(
            "Demo Laptop".into(),
            first.code.clone(),
            None,
            joining.clone(),
        )
        .unwrap();
    joining.wait_for("the choice", |heard| {
        heard.contains(&Heard::Pairing(PairingEvent::Closed {
            reason: PairingCloseReason::SeveralWindows,
        }))
    });
    let windows = joining.heard().into_iter().find_map(|heard| match heard {
        Heard::Pairing(PairingEvent::ChooseWindow { windows }) => Some(windows),
        _ => None,
    });
    let windows = windows.unwrap();
    assert_eq!(windows.len(), 2);
    assert!(windows.iter().any(|w| w.label == first.window_label));

    // Choosing the Mac's window by the label it shows, the person declines the check code: nothing is stored.
    laptop
        .engine
        .join_pairing(
            "Demo Laptop".into(),
            first.code,
            Some(first.window_label.to_lowercase()),
            joining.clone(),
        )
        .unwrap();
    wait_until("the check code", || {
        joining
            .heard()
            .iter()
            .filter(|h| matches!(h, Heard::Pairing(PairingEvent::ConfirmFingerprint { .. })))
            .count()
            == 1
    });
    laptop.engine.confirm_pairing(false).unwrap();
    joining.wait_for("the mismatch", |heard| {
        heard.contains(&Heard::Pairing(PairingEvent::Closed {
            reason: PairingCloseReason::FingerprintMismatch,
        }))
    });
    assert_eq!(state(&laptop).state, SyncState::NotSetUp);
    mac.engine.cancel_pairing();
    pc.engine.cancel_pairing();
}
