//! UTF-16 as the Windows clipboard and Win32 calls use it.

use std::iter::once;

/// UTF-16LE bytes, as the clipboard holds them, as text up to the first NUL.
#[must_use]
pub fn from_utf16le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// `text` as NUL-terminated UTF-16LE bytes, for the clipboard.
#[must_use]
pub fn to_utf16le(text: &str) -> Vec<u8> {
    wide(text).into_iter().flat_map(u16::to_le_bytes).collect()
}

/// `text` as a NUL-terminated wide string, for Win32 calls.
#[must_use]
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(once(0)).collect()
}

/// A wide string read from Win32, up to the first NUL.
#[must_use]
pub fn from_wide(units: &[u16]) -> String {
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// `text` with Windows line breaks, as a multi-line edit control needs.
#[must_use]
pub fn crlf(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\r\n")
}

/// Bytes up to the first NUL (RTF and other 8-bit clipboard text end with one).
#[must_use]
pub fn until_nul(bytes: &[u8]) -> &[u8] {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    &bytes[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_round_trips_with_one_terminating_nul() {
        let bytes = to_utf16le("示例 text");
        assert_eq!(&bytes[bytes.len() - 2..], &[0, 0]);
        assert_eq!(from_utf16le(&bytes), "示例 text");
    }

    #[test]
    fn reading_stops_at_the_first_nul_and_ignores_an_odd_byte() {
        let mut bytes = to_utf16le("ab");
        bytes.extend_from_slice(&to_utf16le("hidden"));
        bytes.push(7);
        assert_eq!(from_utf16le(&bytes), "ab");
        assert_eq!(from_wide(&wide("cd")), "cd");
        assert_eq!(from_wide(&[0x68, 0x69]), "hi");
    }

    #[test]
    fn line_breaks_become_crlf_once() {
        assert_eq!(crlf("a\nb\r\nc\rd"), "a\r\nb\r\nc\r\nd");
    }

    #[test]
    fn eight_bit_text_ends_at_nul() {
        assert_eq!(until_nul(b"{\\rtf1}\0junk"), b"{\\rtf1}");
        assert_eq!(until_nul(b"plain"), b"plain");
    }
}
