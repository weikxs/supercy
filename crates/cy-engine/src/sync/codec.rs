//! The values of the engine's sync records, before the store seals them.

use std::collections::BTreeMap;

use cy_link::DeviceId;
use cy_model::{Fingerprint, Hlc, ItemId, SecretBytes};
use cy_store::{Record, Space, Store, StoreError};
use cy_sync::{ItemState, Message, OpBody, PauseReason, Pending, PinState, SignedOp};
use serde::{Deserialize, Serialize};

use crate::EngineError;

/// A pin register as stored.
type Pin = Option<(Hlc, bool)>;

fn pin_out(pin: Option<PinState>) -> Pin {
    pin.map(|pin| (pin.at, pin.pinned))
}

fn pin_in(pin: Pin) -> Option<PinState> {
    pin.map(|(at, pinned)| PinState { at, pinned })
}

fn encode(value: &impl Serialize) -> Result<SecretBytes, EngineError> {
    let mut bytes = Vec::new();
    ciborium::into_writer(value, &mut bytes).map_err(|_| EngineError::Internal)?;
    Ok(SecretBytes::new(bytes))
}

fn decode<T: for<'de> Deserialize<'de>>(bytes: &SecretBytes) -> Result<T, EngineError> {
    ciborium::from_reader(bytes.expose()).map_err(|_| EngineError::Store(StoreError::Corrupt))
}

#[derive(Serialize, Deserialize)]
struct PendingValue {
    last_used: Option<Hlc>,
    deleted_at: Option<Hlc>,
    pin: Pin,
}

/// The record of the facts kept for `id`, purged at `until_ms`; linked to the device whose
/// operation stored them last (`None` for this device), so pending facts can be counted per
/// peer.
pub(crate) fn pending_record(
    store: &Store,
    id: ItemId,
    pending: Pending,
    by: Option<DeviceId>,
    until_ms: u64,
) -> Result<Record, EngineError> {
    Ok(Record {
        space: Space::Pending,
        key: store.blind(id.as_bytes()).to_vec(),
        link: by.map(|device| pending_link(store, device)),
        until_ms: Some(until_ms),
        value: encode(&PendingValue {
            last_used: pending.last_used,
            deleted_at: pending.deleted_at,
            pin: pin_out(pending.pin),
        })?,
    })
}

/// What pending facts stored by `device`'s operations are linked to.
pub(crate) fn pending_link(store: &Store, device: DeviceId) -> Vec<u8> {
    store
        .blind(&[b"pending-by\0".as_slice(), &device.0].concat())
        .to_vec()
}

pub(crate) fn read_pending(value: &SecretBytes) -> Result<Pending, EngineError> {
    let stored: PendingValue = decode(value)?;
    Ok(Pending {
        last_used: stored.last_used,
        deleted_at: stored.deleted_at,
        pin: pin_in(stored.pin),
    })
}

/// A deleted item whose content is gone: what the merge still needs to know about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tombstone {
    pub(crate) id: ItemId,
    pub(crate) fingerprint: Fingerprint,
    pub(crate) state: ItemState,
}

#[derive(Serialize, Deserialize)]
struct TombstoneValue {
    id: ItemId,
    fingerprint: Fingerprint,
    last_used: Hlc,
    deleted_at: Option<Hlc>,
    pin: Pin,
}

/// The record of `tombstone`, purged at `until_ms`; found by the item's fingerprint.
pub(crate) fn tombstone_record(
    store: &Store,
    tombstone: &Tombstone,
    until_ms: u64,
) -> Result<Record, EngineError> {
    Ok(Record {
        space: Space::Tombstone,
        key: store.blind(tombstone.id.as_bytes()).to_vec(),
        link: Some(tombstone.fingerprint.0.to_vec()),
        until_ms: Some(until_ms),
        value: encode(&TombstoneValue {
            id: tombstone.id,
            fingerprint: tombstone.fingerprint,
            last_used: tombstone.state.last_used,
            deleted_at: tombstone.state.deleted_at,
            pin: pin_out(tombstone.state.pin),
        })?,
    })
}

pub(crate) fn read_tombstone(value: &SecretBytes) -> Result<Tombstone, EngineError> {
    let stored: TombstoneValue = decode(value)?;
    Ok(Tombstone {
        id: stored.id,
        fingerprint: stored.fingerprint,
        state: ItemState {
            last_used: stored.last_used,
            deleted_at: stored.deleted_at,
            pin: pin_in(stored.pin),
        },
    })
}

/// The record saying that another device's `id` is local item `local`.
pub(crate) fn alias_record(store: &Store, id: ItemId, local: ItemId) -> Record {
    alias_named(store.blind(id.as_bytes()).to_vec(), store, local)
}

/// The alias record named `key` (a hash of the other device's id), pointing at `local`.
pub(crate) fn alias_named(key: Vec<u8>, store: &Store, local: ItemId) -> Record {
    Record {
        space: Space::Alias,
        key,
        link: Some(store.blind(local.as_bytes()).to_vec()),
        until_ms: None,
        value: SecretBytes::new(local.as_bytes().to_vec()),
    }
}

pub(crate) fn read_alias(value: &SecretBytes) -> Result<ItemId, EngineError> {
    ItemId::from_slice(value.expose()).map_err(|_| EngineError::Store(StoreError::Corrupt))
}

/// The key of this device's operation `seq` in its log: the number, big-endian, so the log
/// sorts by it.
pub(crate) fn op_key(seq: u64) -> Vec<u8> {
    seq.to_be_bytes().to_vec()
}

/// The local item a logged operation is about, which its record is linked to: the item of a
/// push, use, delete or pin, and the local item a redirect keeps. `None` for a clear.
const fn logged_item(body: &OpBody) -> Option<ItemId> {
    match body {
        OpBody::Push { id, .. }
        | OpBody::Touch { id, .. }
        | OpBody::Delete { id, .. }
        | OpBody::Pin { id, .. } => Some(*id),
        OpBody::Redirect { to, .. } => Some(*to),
        OpBody::Clear { .. } => None,
    }
}

/// What the log records about item `id` are linked to.
pub(crate) fn op_link(store: &Store, id: ItemId) -> Vec<u8> {
    store.blind(id.as_bytes()).to_vec()
}

/// The log record of this device's operation `op`, purged at `until_ms`; linked to the item it
/// is about, so the operations about an item can be found (and dropped when it turns
/// sensitive).
pub(crate) fn op_record(store: &Store, op: &SignedOp, until_ms: u64) -> Record {
    Record {
        space: Space::OwnOp,
        key: op_key(op.seq),
        link: logged_item(&op.body).map(|id| op_link(store, id)),
        until_ms: Some(until_ms),
        value: SecretBytes::new(Message::Op(op.clone()).encode().to_vec()),
    }
}

pub(crate) fn read_op(value: &SecretBytes) -> Result<SignedOp, EngineError> {
    // The log keeps whole operations; an image may be larger than one frame.
    match Message::decode_whole(value.expose()) {
        Ok(Message::Op(op)) => Ok(op),
        _ => Err(EngineError::Store(StoreError::Corrupt)),
    }
}

/// A number stored big-endian.
pub(crate) fn u64_value(value: u64) -> SecretBytes {
    SecretBytes::new(value.to_be_bytes().to_vec())
}

pub(crate) fn read_u64(value: &SecretBytes) -> Result<u64, EngineError> {
    <[u8; 8]>::try_from(value.expose())
        .map(u64::from_be_bytes)
        .map_err(|_| EngineError::Store(StoreError::Corrupt))
}

/// A paused peer as stored.
#[derive(Serialize, Deserialize)]
struct PausedValue {
    device: [u8; 32],
    reason: u8,
}

const fn reason_code(reason: PauseReason) -> u8 {
    match reason {
        PauseReason::ManyDeletes => 1,
        PauseReason::EvictsLocalHistory => 2,
    }
}

/// The reason stored as `code`. A code this build does not know still pauses the peer: reading
/// a pause back never lifts it.
const fn reason_of(code: u8) -> PauseReason {
    match code {
        2 => PauseReason::EvictsLocalHistory,
        _ => PauseReason::ManyDeletes,
    }
}

/// The record of the peers this device paused, and why.
pub(crate) fn paused_value(
    peers: &BTreeMap<DeviceId, PauseReason>,
) -> Result<SecretBytes, EngineError> {
    let stored: Vec<PausedValue> = peers
        .iter()
        .map(|(device, reason)| PausedValue {
            device: device.0,
            reason: reason_code(*reason),
        })
        .collect();
    encode(&stored)
}

pub(crate) fn read_paused(
    value: &SecretBytes,
) -> Result<BTreeMap<DeviceId, PauseReason>, EngineError> {
    let stored: Vec<PausedValue> = decode(value)?;
    Ok(stored
        .into_iter()
        .map(|peer| (DeviceId(peer.device), reason_of(peer.reason)))
        .collect())
}

/// What catch-up sent a peer: `(when, items)` pairs.
pub(crate) fn allowance_value(sent: &[(u64, u64)]) -> Result<SecretBytes, EngineError> {
    encode(&sent)
}

pub(crate) fn read_allowance(value: &SecretBytes) -> Result<Vec<(u64, u64)>, EngineError> {
    decode(value)
}
