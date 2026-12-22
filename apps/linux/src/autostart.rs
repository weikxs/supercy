//! Starting at login: a desktop entry in `$XDG_CONFIG_HOME/autostart` (the XDG Autostart
//! specification), which desktop environments start when the user logs in.

/// The entry's file name in the autostart folder.
pub const FILE_NAME: &str = "supercy.desktop";
/// The icon name, as the package installs it.
pub const ICON: &str = "io.github.weikxs.Supercy";

/// The desktop entry that starts `exe`.
#[must_use]
pub fn entry(exe: &str, comment: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Supercy\nComment={comment}\nExec={}\n\
         Icon={ICON}\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
        exec_value(exe)
    )
}

/// `exe` as the `Exec` key's value: quoted when it holds a reserved character, with the
/// characters the specification names escaped inside the quotes, then backslashes escaped again
/// for the string value.
#[must_use]
pub fn exec_value(exe: &str) -> String {
    const RESERVED: &[char] = &[
        ' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(',
        ')', '`', '%',
    ];
    if !exe.contains(RESERVED) {
        return exe.to_owned();
    }
    let mut quoted = String::from("\"");
    for c in exe.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\")
}

/// Whether an entry with these contents starts `exe` at login: its program is `exe` and it is
/// neither hidden nor switched off.
#[must_use]
pub fn starts(contents: &str, exe: &str) -> bool {
    let mut program = None;
    for line in contents.lines().map(str::trim) {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match (key.trim(), value.trim()) {
            ("Hidden", "true") | ("X-GNOME-Autostart-enabled", "false") => return false,
            ("Exec", value) => program = first_argument(value),
            _ => {}
        }
    }
    program.as_deref() == Some(exe)
}

/// The program of an `Exec` value: the first argument, unquoted and unescaped.
fn first_argument(value: &str) -> Option<String> {
    let value = value.replace("\\\\", "\\");
    let mut chars = value.chars();
    let mut out = String::new();
    match chars.next()? {
        '"' => {
            while let Some(c) = chars.next() {
                match c {
                    '\\' => out.push(chars.next()?),
                    '"' => return Some(out.replace("%%", "%")),
                    _ => out.push(c),
                }
            }
            None
        }
        first => {
            out.push(first);
            out.extend(chars.take_while(|c| !c.is_whitespace()));
            Some(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_paths_are_written_as_they_are() {
        let text = entry("/usr/bin/supercy", "Clipboard history");
        assert!(text.starts_with("[Desktop Entry]\n"));
        assert!(text.contains("\nExec=/usr/bin/supercy\n"));
        assert!(text.contains("\nIcon=io.github.weikxs.Supercy\n"));
        assert!(starts(&text, "/usr/bin/supercy"));
        assert!(!starts(&text, "/usr/local/bin/supercy"));
    }

    #[test]
    fn paths_with_spaces_and_specials_are_quoted_and_recognised() {
        let exe = "/opt/Super cy/$bin/supercy";
        let value = exec_value(exe);
        assert_eq!(value, "\"/opt/Super cy/\\\\$bin/supercy\"");
        assert!(starts(&entry(exe, "x"), exe));
        let percent = "/opt/100%/supercy";
        assert!(starts(&entry(percent, "x"), percent));
    }

    #[test]
    fn hidden_or_switched_off_entries_do_not_start() {
        let text = entry("/usr/bin/supercy", "x");
        assert!(!starts(&format!("{text}Hidden=true\n"), "/usr/bin/supercy"));
        let off = text.replace(
            "X-GNOME-Autostart-enabled=true",
            "X-GNOME-Autostart-enabled=false",
        );
        assert!(!starts(&off, "/usr/bin/supercy"));
        assert!(!starts("", "/usr/bin/supercy"));
        assert!(!starts("Exec=\"/unterminated", "/unterminated"));
    }

    #[test]
    fn arguments_after_the_program_are_ignored() {
        assert!(starts(
            "[Desktop Entry]\nExec=/usr/bin/supercy --quiet\n",
            "/usr/bin/supercy"
        ));
    }
}
