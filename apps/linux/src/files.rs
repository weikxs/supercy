//! Copied files: the `file://` URLs of `text/uri-list` and the paths they stand for, and the
//! formats file managers read when files are pasted.

/// A local path from a `file://` URL (`file:///home/a%20b` or `file://localhost/...`); `None`
/// for other URLs, other hosts or broken escapes.
#[must_use]
pub fn path_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut iter = path.bytes();
    while let Some(byte) = iter.next() {
        if byte == b'%' {
            let high = hex_value(iter.next()?)?;
            let low = hex_value(iter.next()?)?;
            bytes.push((high << 4) | low);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).ok()
}

fn hex_value(digit: u8) -> Option<u8> {
    char::from(digit)
        .to_digit(16)
        .and_then(|value| u8::try_from(value).ok())
}

/// `text/uri-list` for these URLs: one per line, each line ending in CR LF (RFC 2483).
#[must_use]
pub fn uri_list(urls: &[String]) -> Vec<u8> {
    urls.iter()
        .flat_map(|url| url.bytes().chain(*b"\r\n"))
        .collect()
}

/// `x-special/gnome-copied-files`, which GNOME's and other file managers paste: `copy`, then one
/// URL per line.
#[must_use]
pub fn gnome_copied_files(urls: &[String]) -> Vec<u8> {
    let mut out = String::from("copy");
    for url in urls {
        out.push('\n');
        out.push_str(url);
    }
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls_become_paths() {
        assert_eq!(
            path_of("file:///tmp/supercy-test/a%20b.txt").as_deref(),
            Some("/tmp/supercy-test/a b.txt")
        );
        assert_eq!(
            path_of("file://localhost/tmp/%E4%BC%9A.txt").as_deref(),
            Some("/tmp/会.txt")
        );
        assert_eq!(path_of("file://server/share/a"), None);
        assert_eq!(path_of("https://example.com/a"), None);
        assert_eq!(path_of("file:///tmp/%zz"), None);
        assert_eq!(path_of("file:///tmp/%4"), None);
        assert_eq!(path_of("file:///tmp/%FF"), None, "not UTF-8");
    }

    #[test]
    fn file_lists_are_written_for_apps_and_file_managers() {
        let urls = vec!["file:///tmp/a".to_owned(), "file:///tmp/b".to_owned()];
        assert_eq!(uri_list(&urls), b"file:///tmp/a\r\nfile:///tmp/b\r\n");
        assert_eq!(
            gnome_copied_files(&urls),
            b"copy\nfile:///tmp/a\nfile:///tmp/b"
        );
    }
}
