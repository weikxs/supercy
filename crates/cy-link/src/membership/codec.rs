//! CBOR encoding of membership events and clock stamps.
//!
//! An event's kind is kept exactly as received when this version does not know it, or knows it but finds
//! other fields as well: it is signed, so it must travel on unchanged, and it is then ignored for membership.
//! A kind this version knows that lacks one of its fields (as an older format would) is refused as damaged
//! instead: kept as an unknown kind, a join would silently count for nothing and the group would empty.

use ciborium::Value;
use cy_model::{DeviceTag, Hlc};

use super::{MemberEvent, MemberKind, Platform};
use crate::identity::DeviceId;

const EVENT_KIND: u64 = 1;
const EVENT_AUTHOR: u64 = 2;
const EVENT_STAMP: u64 = 3;
const EVENT_SIGNATURE: u64 = 4;

const KIND_CODE: u64 = 0;
const KIND_DEVICE: u64 = 1;
const JOIN_DX_PUBLIC: u64 = 2;
const JOIN_DX_CERT: u64 = 3;
const JOIN_PLATFORM: u64 = 4;
const JOIN_NONCE: u64 = 5;
const JOIN_CONSENT: u64 = 6;
const RENAME_NAME: u64 = 2;
const REMOVE_JOIN: u64 = 2;

const KIND_JOIN: u64 = 1;
const KIND_REMOVE: u64 = 2;
const KIND_RENAME: u64 = 3;
const KIND_CONFIRM: u64 = 4;

/// Stored or received group data could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the group data is damaged")]
pub struct DecodeError;

pub(crate) fn int(n: u64) -> Value {
    Value::Integer(n.into())
}

/// The canonical CBOR of an event's kind, which its signature covers.
pub(crate) fn encode_kind(kind: &MemberKind) -> Vec<u8> {
    let mut bytes = Vec::new();
    // Serializing an in-memory value into a Vec cannot fail.
    let _ = ciborium::ser::into_writer(&kind_to_value(kind), &mut bytes);
    bytes
}

/// The CBOR of one event, as stored and as sent.
pub(crate) fn event_to_value(event: &MemberEvent) -> Value {
    Value::Map(vec![
        (int(EVENT_KIND), kind_to_value(&event.kind)),
        (int(EVENT_AUTHOR), Value::Bytes(event.author.0.to_vec())),
        (int(EVENT_STAMP), hlc_to_value(event.stamp)),
        (int(EVENT_SIGNATURE), Value::Bytes(event.signature.to_vec())),
    ])
}

/// Reads one event written by [`event_to_value`].
pub(crate) fn event_from_value(value: Value) -> Result<MemberEvent, DecodeError> {
    let Value::Map(pairs) = value else {
        return Err(DecodeError);
    };
    if pairs.len() != 4 {
        return Err(DecodeError);
    }
    let kind = kind_from_value(field(&pairs, EVENT_KIND)?.clone())?;
    let author = DeviceId(fixed(field(&pairs, EVENT_AUTHOR)?)?);
    let stamp = hlc_from_value(field(&pairs, EVENT_STAMP)?)?;
    let signature = fixed(field(&pairs, EVENT_SIGNATURE)?)?;
    Ok(MemberEvent {
        kind,
        author,
        stamp,
        signature,
    })
}

fn kind_to_value(kind: &MemberKind) -> Value {
    let device = |d: &DeviceId| (int(KIND_DEVICE), Value::Bytes(d.0.to_vec()));
    match kind {
        MemberKind::Join {
            device: joined,
            dx_public,
            dx_cert,
            platform,
            nonce,
            consent,
        } => Value::Map(vec![
            (int(KIND_CODE), int(KIND_JOIN)),
            device(joined),
            (int(JOIN_DX_PUBLIC), Value::Bytes(dx_public.to_vec())),
            (int(JOIN_DX_CERT), Value::Bytes(dx_cert.to_vec())),
            (int(JOIN_PLATFORM), int(platform_code(*platform))),
            (int(JOIN_NONCE), Value::Bytes(nonce.to_vec())),
            (int(JOIN_CONSENT), Value::Bytes(consent.to_vec())),
        ]),
        MemberKind::Remove {
            device: removed,
            join,
        } => Value::Map(vec![
            (int(KIND_CODE), int(KIND_REMOVE)),
            device(removed),
            (int(REMOVE_JOIN), Value::Bytes(join.to_vec())),
        ]),
        MemberKind::Confirm { device: confirmed } => {
            Value::Map(vec![(int(KIND_CODE), int(KIND_CONFIRM)), device(confirmed)])
        }
        MemberKind::Rename {
            device: renamed,
            name,
        } => Value::Map(vec![
            (int(KIND_CODE), int(KIND_RENAME)),
            device(renamed),
            (int(RENAME_NAME), Value::Text(name.clone())),
        ]),
        MemberKind::Other { body, .. } => body.clone(),
    }
}

fn kind_from_value(value: Value) -> Result<MemberKind, DecodeError> {
    let Value::Map(pairs) = &value else {
        return Err(DecodeError);
    };
    let code = uint(field(pairs, KIND_CODE)?)?;
    if required_keys(code).is_some_and(|keys| !keys.iter().all(|key| field(pairs, *key).is_ok())) {
        return Err(DecodeError);
    }
    match known_kind(code, pairs) {
        Some(kind) => Ok(kind),
        None => Ok(MemberKind::Other {
            kind: code,
            body: value,
        }),
    }
}

/// The fields of a kind this version knows; `None` for a kind it does not know.
const fn required_keys(code: u64) -> Option<&'static [u64]> {
    let keys: &'static [u64] = match code {
        KIND_JOIN => &[
            KIND_CODE,
            KIND_DEVICE,
            JOIN_DX_PUBLIC,
            JOIN_DX_CERT,
            JOIN_PLATFORM,
            JOIN_NONCE,
            JOIN_CONSENT,
        ],
        KIND_REMOVE => &[KIND_CODE, KIND_DEVICE, REMOVE_JOIN],
        KIND_CONFIRM => &[KIND_CODE, KIND_DEVICE],
        KIND_RENAME => &[KIND_CODE, KIND_DEVICE, RENAME_NAME],
        _ => return None,
    };
    Some(keys)
}

/// A kind this version understands completely, or `None` to keep it as received.
fn known_kind(code: u64, pairs: &[(Value, Value)]) -> Option<MemberKind> {
    let keys = required_keys(code)?;
    // Exactly these keys, each once: anything more is kept as received.
    if pairs.len() != keys.len() || !keys.iter().all(|key| field(pairs, *key).is_ok()) {
        return None;
    }
    let get = |key: u64| field(pairs, key).ok();
    let device = DeviceId(fixed(get(KIND_DEVICE)?).ok()?);
    let kind = match code {
        KIND_JOIN => MemberKind::Join {
            device,
            dx_public: fixed(get(JOIN_DX_PUBLIC)?).ok()?,
            dx_cert: fixed(get(JOIN_DX_CERT)?).ok()?,
            platform: platform_from_code(uint(get(JOIN_PLATFORM)?).ok()?),
            nonce: fixed(get(JOIN_NONCE)?).ok()?,
            consent: fixed(get(JOIN_CONSENT)?).ok()?,
        },
        KIND_REMOVE => MemberKind::Remove {
            device,
            join: fixed(get(REMOVE_JOIN)?).ok()?,
        },
        KIND_CONFIRM => MemberKind::Confirm { device },
        _ => match get(RENAME_NAME)? {
            Value::Text(name) => MemberKind::Rename {
                device,
                name: name.clone(),
            },
            _ => return None,
        },
    };
    Some(kind)
}

/// A stamp as `[wall_ms, counter, device]`.
pub(crate) fn hlc_to_value(hlc: Hlc) -> Value {
    Value::Array(vec![
        int(hlc.wall_ms()),
        int(u64::from(hlc.counter())),
        Value::Bytes(hlc.device().0.to_vec()),
    ])
}

pub(crate) fn hlc_from_value(value: &Value) -> Result<Hlc, DecodeError> {
    let Value::Array(parts) = value else {
        return Err(DecodeError);
    };
    let [wall_ms, counter, device] = parts.as_slice() else {
        return Err(DecodeError);
    };
    let counter = u32::try_from(uint(counter)?).map_err(|_| DecodeError)?;
    Ok(Hlc::new(uint(wall_ms)?, counter, DeviceTag(fixed(device)?)))
}

/// The value under `key` in a CBOR map; an error when it is missing.
pub(crate) fn field(pairs: &[(Value, Value)], key: u64) -> Result<&Value, DecodeError> {
    pairs
        .iter()
        .find(|(k, _)| *k == int(key))
        .map(|(_, v)| v)
        .ok_or(DecodeError)
}

pub(crate) fn uint(value: &Value) -> Result<u64, DecodeError> {
    match value {
        Value::Integer(n) => u64::try_from(*n).map_err(|_| DecodeError),
        _ => Err(DecodeError),
    }
}

/// A byte string of exactly `N` bytes.
pub(crate) fn fixed<const N: usize>(value: &Value) -> Result<[u8; N], DecodeError> {
    match value {
        Value::Bytes(bytes) => bytes.as_slice().try_into().map_err(|_| DecodeError),
        _ => Err(DecodeError),
    }
}

/// The wire number of a platform.
pub(crate) const fn platform_code(platform: Platform) -> u64 {
    match platform {
        Platform::MacOs => 1,
        Platform::Windows => 2,
        Platform::Linux => 3,
        Platform::Ios => 4,
        Platform::Android => 5,
        Platform::Other(code) => code,
    }
}

/// The platform for a wire number; unknown numbers are kept.
pub(crate) const fn platform_from_code(code: u64) -> Platform {
    match code {
        1 => Platform::MacOs,
        2 => Platform::Windows,
        3 => Platform::Linux,
        4 => Platform::Ios,
        5 => Platform::Android,
        other => Platform::Other(other),
    }
}
