//! Where a paste goes back to: the window in front before the history opened, unless that was
//! the taskbar or the notification area (the history was opened from the tray icon).

/// Window classes of the taskbar and the notification area.
const SHELL_CLASSES: [&str; 4] = [
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
];

/// Whether a window of `class` is part of the taskbar, where nothing should be pasted.
#[must_use]
pub fn is_shell_surface(class: &str) -> bool {
    SHELL_CLASSES
        .iter()
        .any(|shell| shell.eq_ignore_ascii_case(class))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_taskbar_is_not_a_paste_target() {
        assert!(is_shell_surface("Shell_TrayWnd"));
        assert!(is_shell_surface("shell_secondarytraywnd"));
        assert!(!is_shell_surface("Notepad"));
        assert!(!is_shell_surface(""));
    }
}
