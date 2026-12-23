//! Copied files: Windows paths, the file URLs the core stores, and `CF_HDROP` data.

use std::fmt::Write as _;

/// The `DROPFILES` header: offset of the names, a point, a flag, and "names are wide".
const DROPFILES_SIZE: u32 = 20;
/// The same size, to index the bytes.
const HEADER_BYTES: usize = 20;
/// Where the "names are wide" flag sits in the `DROPFILES` header.
const WIDE_FLAG_AT: usize = 16;
/// The most names read from one `CF_HDROP` list; the rest of a larger list is left out.
pub const MAX_FILES: usize = 4096;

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

/// The paths in `CF_HDROP` data written by another app, read without trusting it: the offset of
/// the names must lie inside `data`, a name that runs past the end is dropped, reading stops at
/// the empty name that ends the list or after [`MAX_FILES`] names. Wide names are UTF-16LE;
/// 8-bit names (rare, from old apps) are converted by `narrow`, as they use the system code page.
#[must_use]
pub fn paths_of_drop_files(data: &[u8], narrow: impl Fn(&[u8]) -> String) -> Vec<String> {
    let Some(names) = dword_at(data, 0)
        .and_then(|offset| usize::try_from(offset).ok())
        .filter(|&offset| offset >= HEADER_BYTES)
        .and_then(|offset| data.get(offset..))
    else {
        return Vec::new();
    };
    if dword_at(data, WIDE_FLAG_AT).is_some_and(|wide| wide != 0) {
        wide_names(names)
    } else {
        names
            .split(|&byte| byte == 0)
            .zip(names.iter().filter(|&&byte| byte == 0))
            .map(|(name, _)| name)
            .take_while(|name| !name.is_empty())
            .take(MAX_FILES)
            .map(narrow)
            .collect()
    }
}

fn dword_at(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// NUL-terminated UTF-16LE names up to the empty one; a name without its NUL is dropped.
fn wide_names(bytes: &[u8]) -> Vec<String> {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let mut paths = Vec::new();
    let mut rest = units.as_slice();
    while paths.len() < MAX_FILES {
        let Some(end) = rest.iter().position(|&unit| unit == 0) else {
            break;
        };
        if end == 0 {
            break;
        }
        paths.push(String::from_utf16_lossy(&rest[..end]));
        rest = &rest[end + 1..];
    }
    paths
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

    fn lossy(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    #[test]
    fn dropped_files_are_read_back() {
        let paths = vec![r"C:\a.txt".to_owned(), r"D:\季度\b.txt".to_owned()];
        assert_eq!(paths_of_drop_files(&drop_files(&paths), lossy), paths);
        assert!(paths_of_drop_files(&drop_files(&[]), lossy).is_empty());
    }

    #[test]
    fn eight_bit_names_use_the_given_conversion() {
        let mut data = drop_files(&[]);
        data.truncate(HEADER_BYTES);
        data[WIDE_FLAG_AT..WIDE_FLAG_AT + 4].copy_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(b"C:\\x\0C:\\y\0\0");
        assert_eq!(
            paths_of_drop_files(&data, |name| lossy(name).to_uppercase()),
            vec![r"C:\X".to_owned(), r"C:\Y".to_owned()]
        );
        let unterminated = [&data[..HEADER_BYTES], b"C:\\z"].concat();
        assert!(paths_of_drop_files(&unterminated, lossy).is_empty());
    }

    #[test]
    fn hostile_drop_files_are_bounded() {
        assert!(paths_of_drop_files(&[], lossy).is_empty());
        assert!(paths_of_drop_files(&[20, 0, 0], lossy).is_empty());
        let mut far = drop_files(&[r"C:\a".to_owned()]);
        far[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(
            paths_of_drop_files(&far, lossy).is_empty(),
            "offset past the end"
        );
        let mut inside = drop_files(&[r"C:\a".to_owned()]);
        inside[..4].copy_from_slice(&4u32.to_le_bytes());
        assert!(
            paths_of_drop_files(&inside, lossy).is_empty(),
            "offset inside the header"
        );

        let mut cut = drop_files(&[r"C:\a".to_owned(), r"C:\long name".to_owned()]);
        cut.truncate(cut.len() - 8);
        assert_eq!(paths_of_drop_files(&cut, lossy), vec![r"C:\a".to_owned()]);
        cut.push(0x41);
        assert_eq!(
            paths_of_drop_files(&cut, lossy),
            vec![r"C:\a".to_owned()],
            "odd byte"
        );

        let many: Vec<String> = (0..MAX_FILES + 10).map(|n| format!("C:\\{n}")).collect();
        assert_eq!(
            paths_of_drop_files(&drop_files(&many), lossy).len(),
            MAX_FILES
        );
    }
}
