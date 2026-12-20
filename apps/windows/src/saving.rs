//! Saving to files: default names, the file dialog's type list, and what an import did.

use cy_ffi::PinsImport;

use crate::strings::Strings;

/// A date and time on this PC's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    /// The year.
    pub year: u16,
    /// 1 to 12.
    pub month: u16,
    /// 1 to 31.
    pub day: u16,
    /// 0 to 23.
    pub hour: u16,
    /// 0 to 59.
    pub minute: u16,
    /// 0 to 59.
    pub second: u16,
}

/// The suggested name of a saved screenshot: `Supercy 2026-12-20 at 14.05.33.png`, with dots
/// in the time because Windows file names cannot hold colons.
#[must_use]
pub fn screenshot_name(time: LocalTime) -> String {
    let LocalTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = time;
    format!("Supercy {year:04}-{month:02}-{day:02} at {hour:02}.{minute:02}.{second:02}.png")
}

/// The suggested name of an export of the pinned items.
#[must_use]
pub fn pins_name(time: LocalTime) -> String {
    let LocalTime {
        year, month, day, ..
    } = time;
    format!("Supercy pinned items {year:04}-{month:02}-{day:02}.json")
}

/// A file dialog's type list: pairs of a label and a pattern, each ending with a NUL, and one
/// more NUL at the end, as wide text.
#[must_use]
pub fn filter(types: &[(&str, &str)]) -> Vec<u16> {
    let mut out = Vec::new();
    for (label, pattern) in types {
        out.extend(label.encode_utf16());
        out.push(0);
        out.extend(pattern.encode_utf16());
        out.push(0);
    }
    out.push(0);
    out
}

/// What an import did, for the user: one line per kind of result that happened.
#[must_use]
pub fn import_summary(result: &PinsImport, strings: &Strings) -> String {
    [
        (result.added, strings.pins_added),
        (result.pinned_existing, strings.pins_pinned_existing),
        (result.already_pinned, strings.pins_already_pinned),
        (result.skipped, strings.pins_skipped),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, label)| format!("{label}: {count}"))
    .collect::<Vec<_>>()
    .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use cy_ffi::Language;

    const TIME: LocalTime = LocalTime {
        year: 2026,
        month: 12,
        day: 5,
        hour: 9,
        minute: 3,
        second: 7,
    };

    #[test]
    fn names_have_the_date_and_no_colons() {
        assert_eq!(screenshot_name(TIME), "Supercy 2026-12-05 at 09.03.07.png");
        assert_eq!(pins_name(TIME), "Supercy pinned items 2026-12-05.json");
        assert!(!screenshot_name(TIME).contains(':'));
    }

    #[test]
    fn the_type_list_ends_with_two_nuls() {
        let list = filter(&[("PNG", "*.png")]);
        let text = String::from_utf16_lossy(&list);
        assert_eq!(text, "PNG\0*.png\0\0");
    }

    #[test]
    fn the_import_summary_lists_what_happened() {
        let strings = Strings::for_language(Language::English, false);
        let result = PinsImport {
            added: 2,
            pinned_existing: 0,
            already_pinned: 1,
            skipped: 0,
        };
        assert_eq!(
            import_summary(&result, strings),
            "Added: 2\nAlready pinned: 1"
        );
    }
}
