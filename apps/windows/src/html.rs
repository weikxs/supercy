//! The Windows "HTML Format" clipboard type: HTML behind a header of byte offsets.

const START_MARKER: &str = "<!--StartFragment-->";
const END_MARKER: &str = "<!--EndFragment-->";

/// The HTML document of an "HTML Format" entry (what other platforms call HTML), or `None`
/// when the header is missing or its offsets do not fit the data.
#[must_use]
pub fn document_of(cf_html: &[u8]) -> Option<String> {
    let data = crate::text::until_nul(cf_html);
    let header = std::str::from_utf8(&data[..data.len().min(512)]).unwrap_or_else(|error| {
        std::str::from_utf8(&data[..error.valid_up_to()]).unwrap_or_default()
    });
    let offset = |name: &str| -> Option<usize> {
        let start = header.find(name)? + name.len();
        let digits: String = header[start..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '-')
            .collect();
        digits
            .parse::<i64>()
            .ok()
            .and_then(|value| usize::try_from(value).ok())
    };
    let (start, end) = match (offset("StartHTML:"), offset("EndHTML:")) {
        (Some(start), Some(end)) => (start, end),
        _ => (offset("StartFragment:")?, offset("EndFragment:")?),
    };
    let html = data.get(start..end.min(data.len()))?;
    Some(String::from_utf8_lossy(html).into_owned())
}

/// `html` as an "HTML Format" entry, with the fragment markers Windows apps look for.
#[must_use]
pub fn cf_html(html: &str) -> Vec<u8> {
    let body = if html.contains(START_MARKER) && html.contains(END_MARKER) {
        html.to_owned()
    } else {
        format!("<html><body>{START_MARKER}{html}{END_MARKER}</body></html>")
    };
    let header_len = header(0, 0, 0, 0).len();
    let fragment_start = body
        .find(START_MARKER)
        .map_or(0, |at| at + START_MARKER.len());
    let fragment_end = body.find(END_MARKER).unwrap_or(body.len());
    let mut out = header(
        header_len,
        header_len + body.len(),
        header_len + fragment_start,
        header_len + fragment_end,
    )
    .into_bytes();
    out.extend_from_slice(body.as_bytes());
    out
}

/// Offsets are written with ten digits, so the header length is known before they are.
fn header(
    start_html: usize,
    end_html: usize,
    start_fragment: usize,
    end_fragment: usize,
) -> String {
    format!(
        "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\n\
         StartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fragment_is_wrapped_and_read_back_as_its_document() {
        let entry = cf_html("<b>示例</b>");
        let text = String::from_utf8(entry.clone()).unwrap_or_default();
        assert!(text.starts_with("Version:0.9\r\nStartHTML:"));
        let document = document_of(&entry).unwrap_or_default();
        assert_eq!(
            document,
            "<html><body><!--StartFragment--><b>示例</b><!--EndFragment--></body></html>"
        );
    }

    #[test]
    fn offsets_point_at_the_fragment() {
        let entry = cf_html("<i>x</i>");
        let text = String::from_utf8(entry.clone()).unwrap_or_default();
        let value = |name: &str| -> usize {
            let at = text.find(name).unwrap_or(0) + name.len();
            text[at..at + 10].parse().unwrap_or(0)
        };
        assert_eq!(
            &entry[value("StartFragment:")..value("EndFragment:")],
            b"<i>x</i>"
        );
        assert_eq!(value("EndHTML:"), entry.len());
    }

    #[test]
    fn a_document_with_markers_is_kept_as_it_is() {
        let html = "<html><body><!--StartFragment-->a<!--EndFragment--></body></html>";
        assert_eq!(document_of(&cf_html(html)).as_deref(), Some(html));
    }

    #[test]
    fn missing_or_impossible_offsets_give_nothing() {
        assert_eq!(document_of(b"<b>no header</b>"), None);
        assert_eq!(
            document_of(b"Version:0.9\r\nStartHTML:-1\r\nEndHTML:-1\r\nStartFragment:0000000999\r\nEndFragment:0000001000\r\n"),
            None
        );
    }

    #[test]
    fn a_header_without_the_document_offsets_uses_the_fragment() {
        let body = "Version:1.0\r\nStartFragment:0000000080\r\nEndFragment:0000000083\r\n";
        let mut entry = body.as_bytes().to_vec();
        entry.resize(80, b' ');
        entry.extend_from_slice(b"abc\0");
        assert_eq!(document_of(&entry).as_deref(), Some("abc"));
    }
}
