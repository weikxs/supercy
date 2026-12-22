//! Where Supercy keeps its files, after the XDG Base Directory specification: the history in
//! `$XDG_DATA_HOME/supercy`, the shell's preferences in `$XDG_CONFIG_HOME/supercy`, and the login
//! entry in `$XDG_CONFIG_HOME/autostart`.

use std::path::PathBuf;

/// The folder name under the data and config homes.
pub const APP_FOLDER: &str = "supercy";

/// Supercy's folders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dirs {
    /// The history (the encrypted store).
    pub data: PathBuf,
    /// The shell's preferences file.
    pub config: PathBuf,
    /// The desktop entries started at login.
    pub autostart: PathBuf,
}

impl Dirs {
    /// The folders for these environment variables (`var` reads one, `None` when unset); `None`
    /// without a usable home. Relative XDG paths are ignored, as the specification says.
    #[must_use]
    pub fn resolve(var: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let absolute = |name: &str| {
            var(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let home = absolute("HOME");
        let base = |name: &str, fallback: &[&str]| {
            absolute(name).or_else(|| {
                home.as_ref().map(|home| {
                    fallback
                        .iter()
                        .fold(home.clone(), |path, part| path.join(part))
                })
            })
        };
        let data_home = base("XDG_DATA_HOME", &[".local", "share"])?;
        let config_home = base("XDG_CONFIG_HOME", &[".config"])?;
        Some(Self {
            data: data_home.join(APP_FOLDER),
            config: config_home.join(APP_FOLDER),
            autostart: config_home.join("autostart"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(vars: &[(&str, &str)]) -> Option<Dirs> {
        Dirs::resolve(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn the_home_gives_the_default_folders() {
        let dirs = resolve(&[("HOME", "/tmp/supercy-test/home")]).unwrap();
        assert_eq!(
            dirs.data,
            PathBuf::from("/tmp/supercy-test/home/.local/share/supercy")
        );
        assert_eq!(
            dirs.config,
            PathBuf::from("/tmp/supercy-test/home/.config/supercy")
        );
        assert_eq!(
            dirs.autostart,
            PathBuf::from("/tmp/supercy-test/home/.config/autostart")
        );
    }

    #[test]
    fn xdg_variables_win_when_absolute() {
        let dirs = resolve(&[
            ("HOME", "/tmp/supercy-test/home"),
            ("XDG_DATA_HOME", "/tmp/supercy-test/data"),
            ("XDG_CONFIG_HOME", "relative/config"),
        ])
        .unwrap();
        assert_eq!(dirs.data, PathBuf::from("/tmp/supercy-test/data/supercy"));
        assert_eq!(
            dirs.config,
            PathBuf::from("/tmp/supercy-test/home/.config/supercy"),
            "a relative path is ignored"
        );
    }

    #[test]
    fn without_a_home_only_xdg_variables_help() {
        assert_eq!(resolve(&[]), None);
        assert_eq!(resolve(&[("HOME", "not/absolute")]), None);
        let dirs = resolve(&[
            ("XDG_DATA_HOME", "/tmp/supercy-test/d"),
            ("XDG_CONFIG_HOME", "/tmp/supercy-test/c"),
        ])
        .unwrap();
        assert_eq!(
            dirs.autostart,
            PathBuf::from("/tmp/supercy-test/c/autostart")
        );
    }
}
