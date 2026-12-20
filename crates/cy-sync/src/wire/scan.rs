//! A structural check of untrusted CBOR before it is decoded: nesting, the number of values and
//! the kinds allowed, without allocating anything for the content.
//!
//! The sync format uses only unsigned integers, byte and text strings of definite length, arrays,
//! maps and the two booleans. Everything else (negative numbers, tags, floats, `null`,
//! indefinite lengths) is refused here, so the decoder never builds a large tree from a small
//! frame.

use super::DecodeError;
use crate::limits::MAX_DEPTH;

/// The most CBOR values one message may hold.
pub const MAX_VALUES: usize = 65_536;

const MAJOR_UNSIGNED: u8 = 0;
const MAJOR_BYTES: u8 = 2;
const MAJOR_TEXT: u8 = 3;
const MAJOR_ARRAY: u8 = 4;
const MAJOR_MAP: u8 = 5;
const MAJOR_SIMPLE: u8 = 7;
const SIMPLE_FALSE: u8 = 20;
const SIMPLE_TRUE: u8 = 21;

/// Checks that `bytes` is exactly one CBOR value of the allowed kinds, at most [`MAX_DEPTH`]
/// deep and with at most [`MAX_VALUES`] values.
pub fn scan(bytes: &[u8]) -> Result<(), DecodeError> {
    let mut cursor = Cursor {
        bytes,
        pos: 0,
        values: 0,
    };
    cursor.value(1)?;
    if cursor.pos == bytes.len() {
        Ok(())
    } else {
        Err(DecodeError::Malformed)
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
    values: usize,
}

impl Cursor<'_> {
    fn value(&mut self, depth: usize) -> Result<(), DecodeError> {
        if depth > MAX_DEPTH {
            return Err(DecodeError::TooDeep);
        }
        self.values += 1;
        if self.values > MAX_VALUES {
            return Err(DecodeError::TooMany);
        }
        let initial = self.byte()?;
        let major = initial >> 5;
        let info = initial & 0x1f;
        if major == MAJOR_SIMPLE {
            return if info == SIMPLE_FALSE || info == SIMPLE_TRUE {
                Ok(())
            } else {
                Err(DecodeError::Malformed)
            };
        }
        let argument = self.argument(info)?;
        match major {
            MAJOR_UNSIGNED => Ok(()),
            MAJOR_BYTES | MAJOR_TEXT => self.skip(argument),
            MAJOR_ARRAY => (0..argument).try_for_each(|_| self.value(depth + 1)),
            MAJOR_MAP => (0..argument).try_for_each(|_| {
                self.value(depth + 1)?;
                self.value(depth + 1)
            }),
            _ => Err(DecodeError::Malformed),
        }
    }

    fn byte(&mut self) -> Result<u8, DecodeError> {
        let byte = *self.bytes.get(self.pos).ok_or(DecodeError::Malformed)?;
        self.pos += 1;
        Ok(byte)
    }

    /// The argument of a header: in the low bits, or in the next 1, 2, 4 or 8 bytes.
    fn argument(&mut self, info: u8) -> Result<u64, DecodeError> {
        let len = match info {
            0..=23 => return Ok(u64::from(info)),
            24 => 1,
            25 => 2,
            26 => 4,
            27 => 8,
            _ => return Err(DecodeError::Malformed),
        };
        (0..len).try_fold(0u64, |value, _| -> Result<u64, DecodeError> {
            Ok((value << 8) | u64::from(self.byte()?))
        })
    }

    fn skip(&mut self, len: u64) -> Result<(), DecodeError> {
        let len = usize::try_from(len).map_err(|_| DecodeError::Malformed)?;
        let end = self.pos.checked_add(len).ok_or(DecodeError::Malformed)?;
        if end > self.bytes.len() {
            return Err(DecodeError::Malformed);
        }
        self.pos = end;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nested_arrays(depth: usize) -> Vec<u8> {
        let mut bytes = vec![0x81; depth - 1];
        bytes.push(0x00);
        bytes
    }

    #[test]
    fn accepts_the_kinds_sync_uses() {
        // {0: 1, 1: [h'01', "a", true, false]}
        let bytes = [
            0xa2, 0x00, 0x01, 0x01, 0x84, 0x41, 0x01, 0x61, 0x61, 0xf5, 0xf4,
        ];

        assert_eq!(scan(&bytes), Ok(()));
    }

    #[test]
    fn long_arguments_are_read() {
        // 0x1_0000 as a 4-byte argument, and a 2-byte text length.
        let bytes = [0x1a, 0x00, 0x01, 0x00, 0x00];
        let text = [0x79, 0x00, 0x01, 0x61];
        let long = [0x1b, 0, 0, 0, 0, 0, 0, 0, 1];
        let one = [0x18, 0xff];

        assert_eq!(scan(&bytes), Ok(()));
        assert_eq!(scan(&text), Ok(()));
        assert_eq!(scan(&long), Ok(()));
        assert_eq!(scan(&one), Ok(()));
    }

    #[test]
    fn refuses_other_kinds() {
        for bytes in [
            &[0x20][..],             // -1
            &[0xc0, 0x00][..],       // a tag
            &[0xf6][..],             // null
            &[0xf9, 0x00, 0x00][..], // a float
            &[0x9f, 0xff][..],       // an indefinite array
            &[0x1c][..],             // a reserved argument
            &[0x42, 0x01][..],       // bytes cut short
            &[0x5b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff][..],
            &[][..],
            &[0x00, 0x00][..], // trailing bytes
        ] {
            assert_eq!(scan(bytes), Err(DecodeError::Malformed), "{bytes:02x?}");
        }
    }

    #[test]
    fn depth_is_limited() {
        assert_eq!(scan(&nested_arrays(MAX_DEPTH)), Ok(()));
        assert_eq!(
            scan(&nested_arrays(MAX_DEPTH + 1)),
            Err(DecodeError::TooDeep)
        );
    }

    #[test]
    fn the_number_of_values_is_limited() {
        // An array claiming 2^32 elements of one byte each stops at the value limit.
        let mut bytes = vec![0x9a, 0xff, 0xff, 0xff, 0xff];
        bytes.extend(std::iter::repeat_n(0x00, MAX_VALUES + 1));

        assert_eq!(scan(&bytes), Err(DecodeError::TooMany));
    }
}
