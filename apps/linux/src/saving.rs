//! Saving screenshots to files: the suggested name (the same as on Windows).

/// A date and time on this computer's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    /// The year.
    pub year: i32,
    /// 1 to 12.
    pub month: i32,
    /// 1 to 31.
    pub day: i32,
    /// 0 to 23.
    pub hour: i32,
    /// 0 to 59.
    pub minute: i32,
    /// 0 to 59.
    pub second: i32,
}

/// The suggested name of a saved screenshot: `Supercy 2026-12-20 at 14.05.33.png`, with dots in
/// the time as on Windows (whose file names cannot hold colons), so the names match everywhere.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_have_the_date_and_no_colons() {
        let time = LocalTime {
            year: 2026,
            month: 12,
            day: 5,
            hour: 9,
            minute: 3,
            second: 7,
        };
        assert_eq!(screenshot_name(time), "Supercy 2026-12-05 at 09.03.07.png");
        assert!(!screenshot_name(time).contains(':'));
    }
}
