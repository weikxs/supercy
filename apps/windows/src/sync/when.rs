//! Times as the sync windows say them: how long ago, how long left, and the pairing countdown.

use super::fill;
use crate::strings::SyncStrings;

const SECOND_MS: u64 = 1_000;
const MINUTE_MS: u64 = 60 * SECOND_MS;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;

/// A span of time in its largest whole unit: "3 days", "5 h", "12 min" (at least one minute).
#[must_use]
pub fn span(ms: u64, strings: &SyncStrings) -> String {
    let (count, unit) = if ms >= DAY_MS {
        (ms / DAY_MS, strings.days)
    } else if ms >= HOUR_MS {
        (ms / HOUR_MS, strings.hours)
    } else {
        ((ms / MINUTE_MS).max(1), strings.minutes)
    };
    fill(unit, &[&count.to_string()])
}

/// How long before `now_ms` the moment `then_ms` was: "just now" within a minute (or for a moment
/// in the future, from another device's clock), else "5 min ago".
#[must_use]
pub fn ago(now_ms: u64, then_ms: u64, strings: &SyncStrings) -> String {
    let past = now_ms.saturating_sub(then_ms);
    if past < MINUTE_MS {
        return strings.just_now.to_owned();
    }
    fill(strings.ago, &[&span(past, strings)])
}

/// The time left until `until_ms`, as "m:ss" (rounded up, so "0:00" means it is over).
#[must_use]
pub fn countdown(until_ms: u64, now_ms: u64) -> String {
    let seconds = until_ms.saturating_sub(now_ms).div_ceil(SECOND_MS);
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The time left from a number of seconds, as "m:ss".
#[must_use]
pub fn countdown_seconds(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::Strings;
    use cy_ffi::Language;

    fn english() -> &'static SyncStrings {
        &Strings::for_language(Language::English, false).sync
    }

    #[test]
    fn spans_use_the_largest_whole_unit() {
        let strings = english();
        assert_eq!(span(0, strings), "1 min");
        assert_eq!(span(12 * MINUTE_MS + 59 * SECOND_MS, strings), "12 min");
        assert_eq!(span(5 * HOUR_MS + 1, strings), "5 h");
        assert_eq!(span(6 * DAY_MS + 23 * HOUR_MS, strings), "6 days");
    }

    #[test]
    fn ago_says_just_now_for_the_last_minute_and_the_future() {
        let strings = english();
        assert_eq!(ago(100_000, 90_000, strings), "just now");
        assert_eq!(ago(100_000, 200_000, strings), "just now");
        assert_eq!(ago(3 * DAY_MS, 0, strings), "3 days ago");
        let chinese = &Strings::for_language(Language::SimplifiedChinese, false).sync;
        assert_eq!(ago(2 * HOUR_MS, 0, chinese), "2 小时前");
    }

    #[test]
    fn countdowns_round_up_and_stop_at_zero() {
        assert_eq!(countdown(120_000, 0), "2:00");
        assert_eq!(countdown(119_001, 0), "2:00");
        assert_eq!(countdown(61_000, 1_000), "1:00");
        assert_eq!(countdown(5_000, 9_000), "0:00");
        assert_eq!(countdown_seconds(95), "1:35");
    }
}
