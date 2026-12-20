//! Base32 (RFC 4648, upper case, no padding) for the values in the QR code and the mDNS record. Upper case
//! letters and digits fit the QR code's compact alphanumeric mode.

use zeroize::Zeroizing;

const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const BITS_PER_SYMBOL: u32 = 5;
const BITS_PER_BYTE: u32 = 8;
const SYMBOL_MASK: u32 = 0x1f;
const BYTE_MASK: u32 = 0xff;

/// The text is not canonical base32.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the text is not valid base32")]
pub(crate) struct Base32Error;

/// Encodes `bytes`. The result may hold a secret, so it is wiped when dropped.
pub(crate) fn encode(bytes: &[u8]) -> Zeroizing<String> {
    let mut text = Zeroizing::new(String::with_capacity(bytes.len().div_ceil(5) * 8));
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for byte in bytes {
        buffer = (buffer << BITS_PER_BYTE) | u32::from(*byte);
        bits += BITS_PER_BYTE;
        while bits >= BITS_PER_SYMBOL {
            bits -= BITS_PER_SYMBOL;
            text.push(symbol(buffer >> bits));
        }
    }
    if bits > 0 {
        text.push(symbol(buffer << (BITS_PER_SYMBOL - bits)));
    }
    text
}

/// Decodes upper-case base32 without padding. Every value has exactly one spelling: unused trailing bits must
/// be zero.
pub(crate) fn decode(text: &str) -> Result<Zeroizing<Vec<u8>>, Base32Error> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(text.len() * 5 / 8));
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for letter in text.bytes() {
        let value = ALPHABET
            .iter()
            .position(|a| *a == letter)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or(Base32Error)?;
        buffer = (buffer << BITS_PER_SYMBOL) | value;
        bits += BITS_PER_SYMBOL;
        if bits >= BITS_PER_BYTE {
            bits -= BITS_PER_BYTE;
            let byte = u8::try_from((buffer >> bits) & BYTE_MASK).map_err(|_| Base32Error)?;
            bytes.push(byte);
        }
    }
    if bits >= BITS_PER_SYMBOL || buffer & ((1 << bits) - 1) != 0 {
        return Err(Base32Error);
    }
    Ok(bytes)
}

fn symbol(value: u32) -> char {
    u8::try_from(value & SYMBOL_MASK).map_or('A', |index| char::from(ALPHABET[usize::from(index)]))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{Base32Error, decode, encode};

    #[test]
    fn known_values_match_the_standard() {
        // RFC 4648 section 10, without padding.
        assert_eq!(&*encode(b""), "");
        assert_eq!(&*encode(b"f"), "MY");
        assert_eq!(&*encode(b"fo"), "MZXQ");
        assert_eq!(&*encode(b"foo"), "MZXW6");
        assert_eq!(&*encode(b"foob"), "MZXW6YQ");
        assert_eq!(&*encode(b"fooba"), "MZXW6YTB");
        assert_eq!(&*encode(b"foobar"), "MZXW6YTBOI");
        assert_eq!(decode("MZXW6YTBOI").unwrap().as_slice(), b"foobar");
    }

    #[test]
    fn malformed_text_is_refused() {
        assert_eq!(decode("mzxw6").err(), Some(Base32Error), "lower case");
        assert_eq!(
            decode("MZXW1").err(),
            Some(Base32Error),
            "not in the alphabet"
        );
        assert_eq!(decode("MZ=").err(), Some(Base32Error), "padding");
        assert_eq!(decode("M").err(), Some(Base32Error), "too short for a byte");
        assert_eq!(decode("MZ").err(), Some(Base32Error), "nonzero unused bits");
    }

    proptest! {
        #[test]
        fn any_bytes_survive_a_round_trip(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
            let text = encode(&bytes);

            let decoded = decode(&text).unwrap();
            prop_assert_eq!(decoded.as_slice(), bytes.as_slice());
        }
    }
}
