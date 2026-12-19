//! Copied files: Windows paths, the file URLs the core stores, and `CF_HDROP` data.

use std::fmt::Write as _;

/// The `DROPFILES` header: offset of the names, a point, a flag, and "names are wide".
const DROPFILES_SIZE: u32 = 20;

/// A Windows path as a file URL: `C:\a b\c.txt` → `file:///C:/a%20b/c.txt`, and a network path
/// `\\server\share\x` → `file://server/share/x`.
#[must_use]
pub fn file_url(path: &str) -> String {
    let slashed = path.replace('\\', "/");
    let (host, rest) = match slashed.strip_prefix("//") {
        Some(unc) => unc.split_once('/').unwrap_or((unc, "")),
        None => ("", slashed.as_str()),
    };
    let mut url = format!("file://{}/", encode(host));
    url.push_str(&encode(rest.trim_start_matches('/')));
    url
}

/// The Windows path of a file URL, or `None` for anything else.
#[must_use]
pub fn path_of(url: &str) -> Option<String> {
    let rest = url
        .get(..7)
        .filter(|scheme| scheme.eq_ignore_ascii_case("file://"))
        .map(|_| &url[7..])?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let path = decode(path)?;
    if host.is_empty() || host.eq_ignore_ascii_case("localhost") {
        Some(path.replace('/', "\\"))
    } else {
        Some(format!(
            "\\\\{}\\{}",
            decode(host)?,
            path.replace('/', "\\")
        ))
    }
}

/// `CF_HDROP` data for `paths`: the `DROPFILES` header, then each path as wide text with a NUL,
/// then one more NUL.
#[must_use]
pub fn drop_files(paths: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for field in [DROPFILES_SIZE, 0, 0, 0, 1] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    for path in paths {
        out.extend(
            path.encode_utf16()
                .chain(std::iter::once(0))
                .flat_map(u16::to_le_bytes),
        );
    }
    out.extend_from_slice(&[0, 0]);
    out
}

/// Percent-encodes everything but unreserved characters, `/` and the `:` of a drive.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/:".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Undoes percent-encoding; `None` for a broken escape or bytes that are not UTF-8.
fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = text.get(at + 1..at + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_paths_become_file_urls_and_back() {
        let url = file_url(r"D:\Reports\季度 报告.txt");
        assert_eq!(
            url,
            "file:///D:/Reports/%E5%AD%A3%E5%BA%A6%20%E6%8A%A5%E5%91%8A.txt"
        );
        assert_eq!(path_of(&url).as_deref(), Some(r"D:\Reports\季度 报告.txt"));
    }

    #[test]
    fn network_paths_keep_their_server() {
        let url = file_url(r"\\server\share\a#b.txt");
        assert_eq!(url, "file://server/share/a%23b.txt");
        assert_eq!(path_of(&url).as_deref(), Some(r"\\server\share\a#b.txt"));
    }

    #[test]
    fn other_urls_and_broken_escapes_are_refused() {
        assert_eq!(path_of("https://example.com/a"), None);
        assert_eq!(path_of("file:///C:/a%2"), None);
        assert_eq!(path_of("file:///C:/a%ZZ"), None);
        assert_eq!(path_of("FILE://localhost/C:/x").as_deref(), Some(r"C:\x"));
    }

    #[test]
    fn drop_files_has_the_header_wide_names_and_a_final_nul() {
        let data = drop_files(&[r"C:\a".to_owned(), r"D:\b".to_owned()]);
        assert_eq!(&data[..4], &20u32.to_le_bytes());
        assert_eq!(&data[16..20], &1u32.to_le_bytes(), "names are wide");
        let names = crate::text::from_utf16le(&data[20..]);
        assert_eq!(names, r"C:\a");
        assert_eq!(data.len(), 20 + (5 + 5 + 1) * 2);
        assert_eq!(&data[data.len() - 4..], &[0, 0, 0, 0]);
    }
}
