//! Wrappers for copied content: zeroed on drop, never shown by `Debug`.

use std::fmt;

use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zeroize::Zeroizing;

/// Upper bound for the capacity reserved from an untrusted length hint.
const MAX_PREALLOCATION: usize = 4096;

/// Text copied by the user. Its memory is zeroed on drop and `Debug` shows only its length.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct SecretString(Zeroizing<String>);

impl SecretString {
    /// Wraps `value`.
    #[must_use]
    pub fn new(value: String) -> Self {
        Self(Zeroizing::new(value))
    }

    /// The text itself. Never log it.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the text is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<&str> for SecretString {
    fn from(value: &str) -> Self {
        Self::new(value.to_owned())
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretString({} bytes)", self.0.len())
    }
}

impl Serialize for SecretString {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for SecretString {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::new)
    }
}

/// Binary content copied by the user (images, RTF). Zeroed on drop; `Debug` shows only its length.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct SecretBytes(Zeroizing<Vec<u8>>);

impl SecretBytes {
    /// Wraps `value`.
    #[must_use]
    pub fn new(value: Vec<u8>) -> Self {
        Self(Zeroizing::new(value))
    }

    /// The bytes themselves. Never log them.
    #[must_use]
    pub fn expose(&self) -> &[u8] {
        &self.0
    }

    /// Length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are no bytes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<&[u8]> for SecretBytes {
    fn from(value: &[u8]) -> Self {
        Self::new(value.to_vec())
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretBytes({} bytes)", self.0.len())
    }
}

impl Serialize for SecretBytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de> Deserialize<'de> for SecretBytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer
            .deserialize_byte_buf(BytesVisitor)
            .map(Self::new)
    }
}

struct BytesVisitor;

impl<'de> Visitor<'de> for BytesVisitor {
    type Value = Vec<u8>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a byte string")
    }

    fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Vec<u8>, E> {
        Ok(v.to_vec())
    }

    fn visit_byte_buf<E: de::Error>(self, v: Vec<u8>) -> Result<Vec<u8>, E> {
        Ok(v)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<u8>, A::Error> {
        let mut out = Zeroizing::new(Vec::with_capacity(
            seq.size_hint().unwrap_or(0).min(MAX_PREALLOCATION),
        ));
        while let Some(byte) = seq.next_element()? {
            push_zeroizing(&mut out, byte);
        }
        Ok(std::mem::take(&mut *out))
    }
}

/// Pushes `byte`, growing `out` by hand when it is full: the bytes move to a larger buffer and
/// the old one is zeroed, where `Vec::push` would free it with the bytes still in it.
fn push_zeroizing(out: &mut Zeroizing<Vec<u8>>, byte: u8) {
    if out.len() == out.capacity() {
        let mut grown = Vec::with_capacity(out.capacity().saturating_mul(2).max(MIN_GROWTH));
        grown.extend_from_slice(out.as_slice());
        // Dropping the old buffer zeroes it.
        *out = Zeroizing::new(grown);
    }
    out.push(byte);
}

/// Smallest capacity a buffer grows to.
const MIN_GROWTH: usize = 64;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_the_content() {
        let text = SecretString::from("demo-password-123");
        let bytes = SecretBytes::from(&b"demo-bytes"[..]);

        let shown = format!("{text:?} {bytes:?}");

        assert!(!shown.contains("demo-password"));
        assert!(!shown.contains("demo-bytes"));
        assert!(shown.contains("17 bytes"));
    }

    #[test]
    fn byte_sequences_longer_than_the_preallocation_decode_whole() {
        let bytes: Vec<u8> = (0..=255u8)
            .cycle()
            .take(MAX_PREALLOCATION * 3 + 7)
            .collect();
        let input = serde::de::value::SeqDeserializer::<_, serde::de::value::Error>::new(
            bytes.clone().into_iter(),
        );

        let decoded = SecretBytes::deserialize(input).unwrap();

        assert_eq!(decoded.expose(), &bytes[..]);
    }

    #[test]
    fn accessors_report_content_and_length() {
        let text = SecretString::from("Hello from Supercy");
        let empty = SecretBytes::default();

        assert_eq!(text.expose(), "Hello from Supercy");
        assert_eq!(text.len(), 18);
        assert!(!text.is_empty());
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
    }
}
