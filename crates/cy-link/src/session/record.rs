//! The bodies of the session's control records: membership events and tag key envelopes as CBOR arrays.

use ciborium::Value;
use zeroize::Zeroizing;

use super::rekey::RekeyEnvelope;
use super::tag_keys::MAX_EPOCHS;
use crate::channel::message::wipe;
use crate::group::MAX_EVENTS;
use crate::membership::MemberEvent;
use crate::membership::codec::{event_from_value, event_to_value};

/// Received CBOR may nest at most this deep.
const MAX_DEPTH: usize = 16;

pub(crate) fn encode_members(events: &[MemberEvent]) -> Vec<u8> {
    let value = Value::Array(events.iter().map(event_to_value).collect());
    let mut bytes = Vec::new();
    // Serializing an in-memory value into a Vec cannot fail.
    let _ = ciborium::ser::into_writer(&value, &mut bytes);
    bytes
}

pub(crate) fn decode_members(bytes: &[u8]) -> Option<Vec<MemberEvent>> {
    let Value::Array(items) =
        ciborium::de::from_reader_with_recursion_limit(bytes, MAX_DEPTH).ok()?
    else {
        return None;
    };
    if items.len() > MAX_EVENTS {
        return None;
    }
    items
        .into_iter()
        .map(|item| event_from_value(item).ok())
        .collect()
}

pub(crate) fn encode_keys(envelopes: &[RekeyEnvelope]) -> Zeroizing<Vec<u8>> {
    let mut value = Value::Array(envelopes.iter().map(RekeyEnvelope::to_value).collect());
    let mut bytes = Zeroizing::new(Vec::new());
    // Serializing an in-memory value into a Vec cannot fail.
    let _ = ciborium::ser::into_writer(&value, &mut *bytes);
    wipe(&mut value);
    bytes
}

pub(crate) fn decode_keys(bytes: &[u8]) -> Option<Vec<RekeyEnvelope>> {
    let mut value: Value = ciborium::de::from_reader_with_recursion_limit(bytes, MAX_DEPTH).ok()?;
    let envelopes = match &value {
        Value::Array(items) if items.len() <= MAX_EPOCHS => items
            .iter()
            .map(RekeyEnvelope::from_value)
            .collect::<Option<Vec<_>>>(),
        _ => None,
    };
    wipe(&mut value);
    envelopes
}

#[cfg(test)]
mod tests {
    use super::{decode_keys, decode_members, encode_keys, encode_members};
    use crate::group::Group;
    use crate::membership::Platform;
    use crate::session::tag_keys::TagKeyRing;

    #[test]
    fn events_and_keys_survive_encoding_and_garbage_is_refused() {
        let (group, me) = Group::found(Platform::Linux, "Demo-PC", 60_000).unwrap();
        let ring = TagKeyRing::from_group(&group, 60_000);
        let (_, envelope) = ring.rotated(&me, &group, 60_000).unwrap();

        assert_eq!(
            decode_members(&encode_members(group.events())).as_deref(),
            Some(group.events())
        );
        assert_eq!(
            decode_keys(&encode_keys(std::slice::from_ref(&envelope))),
            Some(vec![envelope])
        );
        assert_eq!(decode_members(b"\xff"), None);
        assert_eq!(decode_members(&encode_keys(&[])), Some(Vec::new()));
        assert_eq!(decode_keys(&encode_members(group.events())), None);
        let deep = [0x81u8; 40]
            .iter()
            .copied()
            .chain([0x80])
            .collect::<Vec<_>>();
        assert_eq!(decode_members(&deep), None);
    }
}
