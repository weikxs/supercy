//! The data messages of a pairing, as CBOR maps with the kind under key 0 and the value under key 1.

use ciborium::Value;
use zeroize::Zeroizing;

use crate::channel::MAX_CBOR_DEPTH;
use crate::channel::introduction::Introduction;
use crate::channel::message::wipe;
use crate::group::{Group, MAX_EVENTS};
use crate::membership::MemberEvent;
use crate::membership::codec::{event_from_value, event_to_value, field, fixed, int, uint};

const KEY_KIND: u64 = 0;
const KEY_VALUE: u64 = 1;
const KIND_INTRODUCE: u64 = 1;
const KIND_GROUP: u64 = 2;
const KIND_CREDENTIALS: u64 = 3;
const KIND_ADMITTED: u64 = 4;
const KIND_NAME: u64 = 5;

/// One data message.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PairData {
    /// A device introduces itself.
    Introduce(Introduction),
    /// Opener → joiner: the group, with its tag key.
    Group(Group),
    /// Joiner → opener: the certificate of its new key for the group, and its consent to be admitted by the
    /// opener, bound to this channel's handshake hash.
    Credentials {
        /// The certificate.
        cert: [u8; 64],
        /// The consent.
        consent: [u8; 64],
    },
    /// Opener → joiner: the group's events with the joiner's join.
    Admitted(Vec<MemberEvent>),
    /// Joiner → opener: its name, signed.
    Name(MemberEvent),
}

impl PairData {
    /// The bytes sent; wiped when dropped, since the group holds its tag key.
    pub(crate) fn encode(&self) -> Zeroizing<Vec<u8>> {
        let (kind, value) = match self {
            Self::Introduce(intro) => (KIND_INTRODUCE, intro.to_value()),
            Self::Group(group) => (KIND_GROUP, Value::Bytes(group.to_bytes().to_vec())),
            Self::Credentials { cert, consent } => (
                KIND_CREDENTIALS,
                Value::Array(vec![
                    Value::Bytes(cert.to_vec()),
                    Value::Bytes(consent.to_vec()),
                ]),
            ),
            Self::Admitted(events) => (
                KIND_ADMITTED,
                Value::Array(events.iter().map(event_to_value).collect()),
            ),
            Self::Name(event) => (KIND_NAME, event_to_value(event)),
        };
        let mut message = Value::Map(vec![(int(KEY_KIND), int(kind)), (int(KEY_VALUE), value)]);
        let mut bytes = Zeroizing::new(Vec::new());
        // Serializing an in-memory value into a Vec cannot fail.
        let _ = ciborium::ser::into_writer(&message, &mut *bytes);
        wipe(&mut message);
        bytes
    }

    /// Reads a data message; `None` for anything malformed.
    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let mut message: Value =
            ciborium::de::from_reader_with_recursion_limit(bytes, MAX_CBOR_DEPTH).ok()?;
        let data = Self::from_value(&message);
        wipe(&mut message);
        data
    }

    fn from_value(message: &Value) -> Option<Self> {
        let Value::Map(pairs) = message else {
            return None;
        };
        let value = field(pairs, KEY_VALUE).ok()?;
        let data = match uint(field(pairs, KEY_KIND).ok()?).ok()? {
            KIND_INTRODUCE => Self::Introduce(Introduction::from_value(value).ok()?),
            KIND_GROUP => match value {
                Value::Bytes(bytes) => Self::Group(Group::from_bytes(bytes).ok()?),
                _ => return None,
            },
            KIND_CREDENTIALS => match value {
                Value::Array(parts) => match parts.as_slice() {
                    [cert, consent] => Self::Credentials {
                        cert: fixed(cert).ok()?,
                        consent: fixed(consent).ok()?,
                    },
                    _ => return None,
                },
                _ => return None,
            },
            KIND_ADMITTED => match value {
                Value::Array(events) if events.len() <= MAX_EVENTS => Self::Admitted(
                    events
                        .iter()
                        .map(|e| event_from_value(e.clone()).ok())
                        .collect::<Option<_>>()?,
                ),
                _ => return None,
            },
            KIND_NAME => Self::Name(event_from_value(value.clone()).ok()?),
            _ => return None,
        };
        Some(data)
    }
}

#[cfg(test)]
mod tests {
    use super::PairData;
    use crate::group::Group;
    use crate::membership::Platform;

    fn cbor(value: &ciborium::Value) -> Vec<u8> {
        let mut bytes = Vec::new();
        ciborium::ser::into_writer(value, &mut bytes).unwrap();
        bytes
    }

    #[test]
    fn every_data_message_survives_encoding() {
        let (group, _) = Group::found(Platform::Linux, "Demo-PC", 60_000).unwrap();
        let messages = [
            PairData::Group(group.clone()),
            PairData::Credentials {
                cert: [3; 64],
                consent: [4; 64],
            },
            PairData::Admitted(group.events().to_vec()),
            PairData::Name(group.events()[1].clone()),
        ];

        for message in messages {
            assert_eq!(PairData::decode(&message.encode()), Some(message));
        }
        assert_eq!(PairData::decode(b"\x00"), None);
        let short = PairData::decode(&cbor(&ciborium::Value::Map(vec![
            (
                ciborium::Value::Integer(0.into()),
                ciborium::Value::Integer(3.into()),
            ),
            (
                ciborium::Value::Integer(1.into()),
                ciborium::Value::Array(vec![ciborium::Value::Bytes(vec![3; 64])]),
            ),
        ])));
        assert_eq!(short, None, "credentials without the consent");
    }
}
