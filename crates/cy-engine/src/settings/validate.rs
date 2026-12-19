//! Checking settings against their ranges.

use std::ops::RangeInclusive;

use cy_filter::{FilterPolicy, PatternSet, validate_pattern};
use cy_store::{MAX_ITEMS, MIN_ITEMS};

use super::{
    IMAGE_PREVIEW_RANGE, IMAGE_RANGE, IMAGE_TOTAL_RANGE, MAX_ENTRY_LEN, MAX_LIST_ENTRIES,
    MAX_SHORTCUT_LEN, POLL_RANGE, Settings, TEXT_RANGE, TITLE_LENGTH_RANGE, TTL_RANGE,
    VISIBLE_ITEMS_RANGE,
};

/// A setting outside its allowed range.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("the setting `{field}` is out of range ({allowed})")]
pub struct SettingsError {
    /// The setting's name.
    pub field: &'static str,
    /// The allowed values, for the message.
    pub allowed: String,
}

/// `bytes` in the largest binary unit that divides it, such as `64 KiB`.
fn byte_size(bytes: u64) -> String {
    const UNITS: [(&str, u64); 3] = [("GiB", 1 << 30), ("MiB", 1 << 20), ("KiB", 1 << 10)];
    UNITS
        .iter()
        .find(|(_, size)| bytes >= *size && bytes.is_multiple_of(*size))
        .map_or_else(
            || format!("{bytes} bytes"),
            |(unit, size)| format!("{} {unit}", bytes / size),
        )
}

/// `ms` in the largest unit of time that divides it, such as `10 seconds`.
fn duration(ms: u64) -> String {
    const UNITS: [(&str, u64); 3] = [
        ("hours", 3_600_000),
        ("minutes", 60_000),
        ("seconds", 1_000),
    ];
    UNITS
        .iter()
        .find(|(_, size)| ms >= *size && ms.is_multiple_of(*size))
        .map_or_else(
            || format!("{ms} ms"),
            |(unit, size)| format!("{} {unit}", ms / size),
        )
}

/// The ends of `range`, each written by `write`: `1 KiB to 2 MiB`.
fn span<T: Copy>(range: &RangeInclusive<T>, write: impl Fn(T) -> String) -> String {
    format!("{} to {}", write(*range.start()), write(*range.end()))
}

fn check(ok: bool, field: &'static str, allowed: &str) -> Result<(), SettingsError> {
    if ok {
        Ok(())
    } else {
        Err(SettingsError {
            field,
            allowed: allowed.to_owned(),
        })
    }
}

fn valid_entry(entry: &str) -> bool {
    !entry.trim().is_empty() && entry.len() <= MAX_ENTRY_LEN && !entry.chars().any(char::is_control)
}

fn check_list(list: &[String], field: &'static str) -> Result<(), SettingsError> {
    let ok = list.len() <= MAX_LIST_ENTRIES && list.iter().all(|entry| valid_entry(entry));
    check(ok, field, "at most 256 entries of 1 to 255 characters")
}

fn valid_shortcut(shortcut: &str) -> bool {
    !shortcut.is_empty()
        && shortcut.len() <= MAX_SHORTCUT_LEN
        && shortcut.chars().all(|c| c.is_ascii_graphic())
}

impl Settings {
    /// Checks every setting against its range.
    ///
    /// # Errors
    ///
    /// The first setting out of range; for patterns, which one and why.
    pub fn validate(&self) -> Result<(), SettingsError> {
        self.validated_policy().map(|_| ())
    }

    /// Checks every setting like [`Settings::validate`] and returns the capture filter's policy,
    /// compiling the ignore patterns once for both.
    ///
    /// # Errors
    ///
    /// The first setting out of range; for patterns, which one and why.
    pub fn validated_policy(&self) -> Result<FilterPolicy, SettingsError> {
        let items =
            usize::try_from(self.max_items).is_ok_and(|n| (MIN_ITEMS..=MAX_ITEMS).contains(&n));
        check(
            items,
            "max_items",
            &span(&(MIN_ITEMS..=MAX_ITEMS), |n| n.to_string()),
        )?;
        check(
            TEXT_RANGE.contains(&self.max_text_bytes),
            "max_text_bytes",
            &span(&TEXT_RANGE, |n| byte_size(n.into())),
        )?;
        check(
            IMAGE_RANGE.contains(&self.max_image_bytes),
            "max_image_bytes",
            &span(&IMAGE_RANGE, |n| byte_size(n.into())),
        )?;
        check(
            IMAGE_TOTAL_RANGE.contains(&self.max_image_total_bytes),
            "max_image_total_bytes",
            &span(&IMAGE_TOTAL_RANGE, byte_size),
        )?;
        check(
            self.max_image_total_bytes >= u64::from(self.max_image_bytes),
            "max_image_total_bytes",
            "at least the largest image",
        )?;
        check(
            TTL_RANGE.contains(&self.sensitive_ttl_ms),
            "sensitive_ttl_ms",
            &span(&TTL_RANGE, duration),
        )?;
        check(
            POLL_RANGE.contains(&self.poll_interval_ms),
            "poll_interval_ms",
            &format!("{} ms", span(&POLL_RANGE, |n| n.to_string())),
        )?;
        check(
            VISIBLE_ITEMS_RANGE.contains(&self.visible_items),
            "visible_items",
            &span(&VISIBLE_ITEMS_RANGE, |n| n.to_string()),
        )?;
        check(
            IMAGE_PREVIEW_RANGE.contains(&self.image_preview_height),
            "image_preview_height",
            &span(&IMAGE_PREVIEW_RANGE, |n| n.to_string()),
        )?;
        check(
            TITLE_LENGTH_RANGE.contains(&self.title_length),
            "title_length",
            &span(&TITLE_LENGTH_RANGE, |n| n.to_string()),
        )?;
        check(
            valid_shortcut(&self.history_shortcut),
            "history_shortcut",
            "1 to 64 printable characters",
        )?;
        check(
            valid_shortcut(&self.capture_shortcut),
            "capture_shortcut",
            "1 to 64 printable characters",
        )?;
        check_list(&self.ignored_apps, "ignored_apps")?;
        check_list(&self.allowed_apps, "allowed_apps")?;
        check_list(&self.ignored_types, "ignored_types")?;
        let patterns = PatternSet::new(&self.ignore_patterns).map_err(|e| SettingsError {
            field: "ignore_patterns",
            allowed: e.to_string(),
        })?;
        Ok(self.policy_with(patterns))
    }
}

/// Checks one ignore pattern for the settings screen; the error says what is wrong.
///
/// # Errors
///
/// The parser's message.
pub fn check_pattern(pattern: &str) -> Result<(), String> {
    validate_pattern(pattern)
}

#[cfg(test)]
mod tests {
    use super::super::{MIB, MIB_U64};
    use super::*;

    /// A change to the defaults, and the setting validation should name.
    type Case = (fn(&mut Settings), &'static str);

    /// The field named by validation after `change`.
    fn invalid_field(change: fn(&mut Settings)) -> Result<(), &'static str> {
        let mut settings = Settings::default();
        change(&mut settings);
        settings.validate().map_err(|e| e.field)
    }

    #[test]
    fn each_out_of_range_number_is_named() {
        let cases: [Case; 10] = [
            (|s| s.max_items = 49, "max_items"),
            (|s| s.max_items = 10_001, "max_items"),
            (|s| s.max_text_bytes = 10, "max_text_bytes"),
            (|s| s.max_image_bytes = 9 * MIB, "max_image_bytes"),
            (|s| s.max_image_total_bytes = 0, "max_image_total_bytes"),
            (|s| s.sensitive_ttl_ms = 1, "sensitive_ttl_ms"),
            (|s| s.poll_interval_ms = 50, "poll_interval_ms"),
            (|s| s.visible_items = 1, "visible_items"),
            (|s| s.image_preview_height = 1_000, "image_preview_height"),
            (
                |s| {
                    s.max_image_bytes = 8 * MIB;
                    s.max_image_total_bytes = 2 * MIB_U64;
                },
                "max_image_total_bytes",
            ),
        ];

        for (change, field) in cases {
            assert_eq!(invalid_field(change), Err(field));
        }
    }

    #[test]
    fn range_messages_are_written_from_the_ranges() {
        let allowed = |change: fn(&mut Settings)| {
            let mut settings = Settings::default();
            change(&mut settings);
            settings.validate().map_err(|e| e.allowed)
        };

        assert_eq!(allowed(|s| s.max_items = 0), Err("50 to 10000".into()));
        assert_eq!(
            allowed(|s| s.max_text_bytes = 0),
            Err("1 KiB to 2 MiB".into())
        );
        assert_eq!(
            allowed(|s| s.max_image_bytes = 0),
            Err("64 KiB to 8 MiB".into())
        );
        assert_eq!(
            allowed(|s| s.max_image_total_bytes = 0),
            Err("1 MiB to 1 GiB".into())
        );
        assert_eq!(
            allowed(|s| s.sensitive_ttl_ms = 0),
            Err("10 seconds to 24 hours".into())
        );
        assert_eq!(
            allowed(|s| s.poll_interval_ms = 0),
            Err("100 to 2000 ms".into())
        );
        assert_eq!(allowed(|s| s.visible_items = 0), Err("5 to 100".into()));
        assert_eq!(
            allowed(|s| s.image_preview_height = 0),
            Err("16 to 400".into())
        );
        assert_eq!(allowed(|s| s.title_length = 0), Err("20 to 300".into()));
        assert_eq!(byte_size(1_500), "1500 bytes");
        assert_eq!(duration(90_000), "90 seconds");
        assert_eq!(duration(1_500), "1500 ms");
    }

    #[test]
    fn each_invalid_text_or_list_is_named() {
        let cases: [Case; 6] = [
            (|s| s.history_shortcut = String::new(), "history_shortcut"),
            (|s| s.capture_shortcut = "cmd 2".into(), "capture_shortcut"),
            (|s| s.ignored_apps = vec![" ".into()], "ignored_apps"),
            (
                |s| s.allowed_apps = vec!["com.example\n".into()],
                "allowed_apps",
            ),
            (|s| s.ignored_types = vec!["a".into(); 257], "ignored_types"),
            (|s| s.ignore_patterns = vec!["(".into()], "ignore_patterns"),
        ];

        for (change, field) in cases {
            assert_eq!(invalid_field(change), Err(field));
        }
    }
}
