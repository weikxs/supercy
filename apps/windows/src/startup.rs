//! Starting with Windows: the command stored under the user's `Run` key.

/// The registry key (under the current user) of the programs Windows starts at sign-in.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The value Supercy writes there.
pub const VALUE_NAME: &str = "Supercy";
/// The longest path Windows hands out, in UTF-16 units.
pub const MAX_PATH_UNITS: usize = 32_768;
/// The first buffer tried for a path (`MAX_PATH`); most paths fit.
const FIRST_PATH_UNITS: usize = 260;

/// The buffer sizes to try for a path whose length is not known in advance, each twice the
/// last, ending at [`MAX_PATH_UNITS`] (a path in a deep folder can pass 1024 units).
#[must_use]
pub fn path_buffer_sizes() -> impl Iterator<Item = usize> {
    std::iter::successors(Some(FIRST_PATH_UNITS), |&size| {
        (size < MAX_PATH_UNITS).then(|| (size * 2).min(MAX_PATH_UNITS))
    })
}

/// The command that starts `exe`: the path in quotes, as paths may contain spaces.
#[must_use]
pub fn command(exe: &str) -> String {
    format!("\"{exe}\"")
}

/// Whether a stored command starts this `exe` (paths compare without case, quotes optional).
#[must_use]
pub fn starts(stored: &str, exe: &str) -> bool {
    let path = stored.trim();
    let path = path
        .strip_prefix('"')
        .and_then(|rest| rest.split_once('"'))
        .map_or(path, |(inside, _)| inside);
    path.to_lowercase() == exe.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_quotes_the_path_and_is_recognised() {
        let exe = r"D:\Apps\Supercy Beta\supercy.exe";
        let stored = command(exe);
        assert_eq!(stored, "\"D:\\Apps\\Supercy Beta\\supercy.exe\"");
        assert!(starts(&stored, exe));
        assert!(starts(r"d:\apps\supercy beta\SUPERCY.EXE", exe));
        assert!(starts(r#""D:\Apps\Supercy Beta\supercy.exe" --quiet"#, exe));
        assert!(!starts(r"D:\Other\supercy.exe", exe));
        assert!(!starts("", exe));
    }

    #[test]
    fn path_buffers_grow_to_the_longest_windows_path() {
        let sizes: Vec<usize> = path_buffer_sizes().collect();
        assert_eq!(sizes.first(), Some(&260));
        assert_eq!(sizes.last(), Some(&MAX_PATH_UNITS));
        assert!(sizes.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(sizes.iter().any(|&size| size > 1024));
    }
}
