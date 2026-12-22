//! Which kind of graphical session Supercy runs in. It records the clipboard, grabs its shortcut
//! and pastes through the X server, which a Wayland session does not allow, so it works on X11
//! only for now.

/// The graphical session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    /// An X11 session: everything works.
    X11,
    /// A Wayland session (`XWayland` included): Supercy says it needs X11 and quits.
    Wayland,
    /// No display at all.
    Headless,
}

/// The session described by these environment variables (`var` reads one, `None` when unset).
/// `XDG_SESSION_TYPE` decides when it is set; otherwise a Wayland display means Wayland.
#[must_use]
pub fn detect(var: impl Fn(&str) -> Option<String>) -> Session {
    let is_set = |name: &str| var(name).is_some_and(|value| !value.trim().is_empty());
    let kind = var("XDG_SESSION_TYPE")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let wayland = kind == "wayland" || (kind != "x11" && is_set("WAYLAND_DISPLAY"));
    if wayland {
        Session::Wayland
    } else if is_set("DISPLAY") {
        Session::X11
    } else {
        Session::Headless
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(vars: &[(&str, &str)]) -> Session {
        detect(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn an_x11_display_is_x11() {
        assert_eq!(session(&[("DISPLAY", ":0")]), Session::X11);
        assert_eq!(
            session(&[("DISPLAY", ":0"), ("XDG_SESSION_TYPE", "x11")]),
            Session::X11
        );
        assert_eq!(
            session(&[
                ("DISPLAY", ":0"),
                ("XDG_SESSION_TYPE", "x11"),
                ("WAYLAND_DISPLAY", "wayland-0")
            ]),
            Session::X11,
            "the session type wins"
        );
    }

    #[test]
    fn wayland_is_recognised_even_with_xwayland() {
        assert_eq!(
            session(&[("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "wayland-0")]),
            Session::Wayland
        );
        assert_eq!(
            session(&[("DISPLAY", ":1"), ("XDG_SESSION_TYPE", "Wayland")]),
            Session::Wayland
        );
    }

    #[test]
    fn no_display_is_headless() {
        assert_eq!(session(&[]), Session::Headless);
        assert_eq!(session(&[("DISPLAY", "  ")]), Session::Headless);
        assert_eq!(session(&[("XDG_SESSION_TYPE", "tty")]), Session::Headless);
    }
}
