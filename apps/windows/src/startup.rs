//! Starting with Windows: the command stored under the user's `Run` key.

/// The registry key (under the current user) of the programs Windows starts at sign-in.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The value Supercy writes there.
pub const VALUE_NAME: &str = "Supercy";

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
}
