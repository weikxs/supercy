//! The records and enums of sync and pairing as the shells see them, and their conversions.
//!
//! Device ids cross the boundary as 64 hexadecimal digits. Network names and gateway addresses
//! only travel from the shell to the core: what comes back names a network only by what the
//! shell itself reported.

use cy_link::session::NetworkObservation as LinkObservation;
use cy_link::session::SyncError;
use cy_link::{DeviceId, Platform};
use cy_sync::PauseReason;

use crate::SupercyError;

/// Bytes of a gateway's hardware address.
const MAC_LEN: usize = 6;
/// Longest network name, in bytes.
const MAX_SSID_LEN: usize = cy_link::session::network::MAX_SSID_LEN;

/// What the shell knows about the network of one network card.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct NetworkObservation {
    /// The card's system name, such as `en0`.
    pub interface: String,
    /// The Wi-Fi network name (SSID) as bytes; `nil` on wired networks or when unknown.
    pub ssid: Option<Vec<u8>>,
    /// The default gateway's hardware address (6 bytes) on this card; `nil` when unknown.
    pub gateway_mac: Option<Vec<u8>>,
}

impl std::fmt::Debug for NetworkObservation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The network name and gateway can identify a place; they are not shown.
        f.debug_struct("NetworkObservation")
            .field("interface", &self.interface)
            .finish_non_exhaustive()
    }
}

impl NetworkObservation {
    /// The observation as cy-link takes it.
    pub(crate) fn to_link(&self) -> Result<LinkObservation, SupercyError> {
        let invalid = |message: &str| SupercyError::InvalidNetwork {
            message: message.to_owned(),
        };
        if self.interface.is_empty() {
            return Err(invalid("a network card has no name"));
        }
        if self
            .ssid
            .as_ref()
            .is_some_and(|ssid| ssid.len() > MAX_SSID_LEN)
        {
            return Err(invalid("a network name is longer than 32 bytes"));
        }
        let gateway_mac = match &self.gateway_mac {
            Some(mac) => Some(
                <[u8; MAC_LEN]>::try_from(mac.as_slice())
                    .map_err(|_| invalid("a gateway hardware address is not 6 bytes"))?,
            ),
            None => None,
        };
        Ok(LinkObservation {
            interface: self.interface.clone(),
            ssid: self.ssid.clone(),
            gateway_mac,
        })
    }
}

/// One network card's network, for the sync settings.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct NetworkStatus {
    /// The card's system name, as the shell reported it.
    pub interface: String,
    /// The network name, as the shell reported it.
    pub ssid: Option<Vec<u8>>,
    /// The network can be approved (it has a name or a gateway).
    pub can_approve: bool,
    /// Sync may listen and announce on this network.
    pub approved: bool,
}

impl std::fmt::Debug for NetworkStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetworkStatus")
            .field("interface", &self.interface)
            .field("can_approve", &self.can_approve)
            .field("approved", &self.approved)
            .finish_non_exhaustive()
    }
}

/// Where sync stands on this device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SyncState {
    /// Not paired with any device yet.
    NotSetUp,
    /// Paired, but sync is switched off.
    Off,
    /// Sync is paused.
    Paused,
    /// Another device removed this one from the group; leave sync to pair again.
    Removed,
    /// Running, but no network card is on an approved network: nothing listens.
    NoApprovedNetwork,
    /// Running: listening and announcing on the approved networks.
    Running,
}

/// Why the group's tag key could not be rotated after a removal or when it aged; sync goes on with
/// the current key. The shell shows it with the sync state (read it with `sync_key_problem` when
/// told `sync_state_changed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SyncKeyProblem {
    /// The group has used up its key epochs: a removed device could keep recognising the others'
    /// announcements. Pair the devices again (leave sync on each, then pair them).
    Exhausted,
    /// The rotation failed for another reason (no random numbers); it is tried again at the next
    /// change of the group.
    Failed,
}

impl From<SyncError> for SyncKeyProblem {
    fn from(error: SyncError) -> Self {
        match error {
            SyncError::Exhausted => Self::Exhausted,
            SyncError::Random | SyncError::NotAMember | SyncError::Damaged => Self::Failed,
        }
    }
}

/// Sync's state and how many devices are connected now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SyncStatus {
    /// The state.
    pub state: SyncState,
    /// Devices with a session now.
    pub connected: u32,
}

/// The platform a device runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DevicePlatform {
    /// macOS.
    MacOs,
    /// Windows.
    Windows,
    /// Linux.
    Linux,
    /// iOS or iPadOS.
    Ios,
    /// Android.
    Android,
    /// A platform a newer version knows.
    Other,
}

impl From<Platform> for DevicePlatform {
    fn from(platform: Platform) -> Self {
        match platform {
            Platform::MacOs => Self::MacOs,
            Platform::Windows => Self::Windows,
            Platform::Linux => Self::Linux,
            Platform::Ios => Self::Ios,
            Platform::Android => Self::Android,
            Platform::Other(_) => Self::Other,
        }
    }
}

/// Why this device paused sync with another device (H4, H5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PeerPauseReason {
    /// It deleted or unpinned many items at once.
    ManyDeletes,
    /// Its items pushed this device's own items out of the history.
    EvictsLocalHistory,
}

impl From<PauseReason> for PeerPauseReason {
    fn from(reason: PauseReason) -> Self {
        match reason {
            PauseReason::ManyDeletes => Self::ManyDeletes,
            PauseReason::EvictsLocalHistory => Self::EvictsLocalHistory,
        }
    }
}

/// A device of the sync group, for the devices page.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SyncDevice {
    /// Its id, 64 hexadecimal digits.
    pub device_id: String,
    /// Its name; `nil` when it has not named itself.
    pub name: Option<String>,
    /// Four hexadecimal digits that tell same-named devices apart (T9).
    pub short_fingerprint: String,
    /// The full fingerprint people compare.
    pub fingerprint: String,
    /// Its platform.
    pub platform: DevicePlatform,
    /// This is the device the app runs on.
    pub is_this_device: bool,
    /// The id of the device that added it (itself for the device that founded the group).
    pub added_by_id: String,
    /// The name of the device that added it, when known.
    pub added_by_name: Option<String>,
    /// When it joined (milliseconds since the Unix epoch, as the adding device stamped it).
    pub joined_at_ms: u64,
    /// When this device last heard from it while sync ran; `nil` when not since the app started.
    pub last_seen_ms: Option<u64>,
    /// It has a session with this device now.
    pub online: bool,
    /// It was added by a device that was removed later and waits for a member to confirm it.
    pub quarantined: bool,
    /// This device paused sync with it, and why.
    pub paused: Option<PeerPauseReason>,
}

/// A soft-deleted item (H4), for the devices page.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct HiddenItem {
    /// What the item shows.
    pub item: crate::ItemSummary,
    /// Restorable until then (milliseconds since the Unix epoch).
    pub restorable_until_ms: u64,
    /// The id of the device whose delete or clear hid it; `nil` for this device.
    pub deleted_by_id: Option<String>,
    /// That device's name, when known.
    pub deleted_by_name: Option<String>,
}

/// An open pairing window, to show on the screen.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct PairingInvite {
    /// The text of the QR code (holds the pairing secret: show it only in the pairing window).
    pub qr_text: String,
    /// The 8-digit code for devices that cannot scan.
    pub code: String,
    /// This device's short fingerprint.
    pub short_fingerprint: String,
    /// The window's label, shown next to the code: the joining device picks the window that shows it.
    /// It comes from the window's random value and changes with every window.
    pub window_label: String,
    /// When the window closes (milliseconds since the Unix epoch).
    pub expires_at_ms: u64,
}

impl std::fmt::Debug for PairingInvite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingInvite")
            .field("short_fingerprint", &self.short_fingerprint)
            .field("window_label", &self.window_label)
            .field("expires_at_ms", &self.expires_at_ms)
            .finish_non_exhaustive()
    }
}

/// A pairing window found on the network.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PairingWindowInfo {
    /// The window's label, as the opening device shows it next to its code; join with it.
    pub label: String,
    /// Seconds it said were left when it was announced.
    pub remaining_seconds: u32,
}

/// Why a pairing ended without a new device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PairingCloseReason {
    /// Nobody completed a code in time.
    Expired,
    /// Three wrong codes: the window closed.
    TooManyWrongCodes,
    /// The code was wrong (the joining side).
    WrongCode,
    /// The check codes were reported different on one of the screens.
    FingerprintMismatch,
    /// Nobody confirmed the check code in time.
    ConfirmTimeout,
    /// The session went silent or ran too long.
    Timeout,
    /// The window is busy with another device.
    Busy,
    /// No pairing window was found, or it could not be reached.
    Unreachable,
    /// Several windows were found; choose one (see `ChooseWindow`) and join again.
    SeveralWindows,
    /// The joining device was removed from this group before; it cannot join again.
    DeviceRemoved,
    /// The joining device is already in the group.
    AlreadyMember,
    /// The group has the most devices allowed (16).
    GroupFull,
    /// The other device runs a version that cannot pair with this one.
    VersionMismatch,
    /// The opening device is not the one the code named, or not in the group it sent.
    WrongDevice,
    /// Someone cancelled, or the connection broke.
    Cancelled,
    /// The pairing finished, but storing it failed.
    Failed,
}

/// What happens during a pairing, in order.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PairingEvent {
    /// A device connected to the window (the opening side).
    PeerConnected,
    /// A device tried a wrong code (the opening side; three close the window).
    WrongCode,
    /// Another device tried to connect while the window was busy with one and was turned away (the
    /// opening side): warn that someone else may be trying to pair.
    OtherDeviceRefused,
    /// The code was right: show the other device and the check code, and ask the person whether
    /// the check code matches the other screen; answer with `confirm_pairing`.
    ConfirmFingerprint {
        /// The other device's name.
        peer_name: String,
        /// Its platform.
        peer_platform: DevicePlatform,
        /// Its full fingerprint.
        fingerprint: String,
        /// This device's full fingerprint, which the other screen shows as the other device's.
        own_fingerprint: String,
        /// The six-digit check code both screens show.
        check_code: String,
    },
    /// Several pairing windows were found for a typed code; join again with one of them.
    ChooseWindow {
        /// The windows found.
        windows: Vec<PairingWindowInfo>,
    },
    /// Paired: the device is in the group (on the joining side, the device that added this one).
    Paired {
        /// The other device.
        device: SyncDevice,
    },
    /// The pairing ended without a new device.
    Closed {
        /// Why.
        reason: PairingCloseReason,
    },
}

/// The device id as 64 hexadecimal digits.
pub(crate) fn device_hex(device: DeviceId) -> String {
    use std::fmt::Write as _;
    device
        .0
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            let _ = write!(out, "{b:02x}"); // writing to a String cannot fail
            out
        })
}

/// The device id in `text`.
pub(crate) fn parse_device(text: &str) -> Result<DeviceId, SupercyError> {
    let invalid = || SupercyError::InvalidDevice {
        message: "a device id is 64 hexadecimal digits".into(),
    };
    if text.len() != 64 || !text.is_ascii() {
        return Err(invalid());
    }
    let mut id = [0u8; 32];
    for (byte, pair) in id.iter_mut().zip(text.as_bytes().chunks(2)) {
        let digits = std::str::from_utf8(pair).map_err(|_| invalid())?;
        *byte = u8::from_str_radix(digits, 16).map_err(|_| invalid())?;
    }
    Ok(DeviceId(id))
}

#[cfg(test)]
mod tests;
