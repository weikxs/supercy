//! What an open pairing window announces on the local network.
//!
//! The record names the window, never the device: the protocol version, the opener's short fingerprint (so
//! the person can pick the right window), the time left and the window's random value. No names, ids, codes
//! or secrets.

use crate::base32;
use crate::identity::is_short_fingerprint;
use crate::transport::Route;

/// The DNS-SD service type of pairing windows.
pub const SERVICE_TYPE: &str = "_supercy-pair._tcp.local.";
const PROTOCOL: &str = "1";

/// What one window announces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announcement {
    /// The opener's short fingerprint.
    pub short_fingerprint: String,
    /// Seconds until the window closes.
    pub remaining_s: u32,
    /// Bound into the handshake, so a connection belongs to this window; not a secret.
    pub window_random: [u8; 16],
}

/// A window someone else opened, as discovery found it.
#[derive(Debug, Clone)]
pub struct FoundWindow {
    /// Its announcement.
    pub announcement: Announcement,
    /// How to reach it.
    pub route: Route,
    /// Other records that announced the same window from elsewhere (one may be a spoof, and so may
    /// [`Self::route`]); the joiner tries them in turn when the first fails.
    pub fallbacks: Vec<Route>,
}

/// A record that is not a window this version can join.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AnnounceError {
    /// Another protocol version.
    #[error("the pairing window uses another protocol version")]
    Version,
    /// A value is missing or malformed.
    #[error("the pairing window's announcement is malformed")]
    Invalid,
}

/// The TXT record, as key-value pairs in a fixed order.
#[must_use]
pub fn to_txt(announcement: &Announcement) -> Vec<(String, String)> {
    vec![
        ("v".to_owned(), PROTOCOL.to_owned()),
        ("f".to_owned(), announcement.short_fingerprint.clone()),
        ("x".to_owned(), announcement.remaining_s.to_string()),
        (
            "r".to_owned(),
            base32::encode(&announcement.window_random).to_string(),
        ),
    ]
}

/// Reads a TXT record.
///
/// # Errors
///
/// Returns [`AnnounceError`].
pub fn from_txt(txt: &[(String, String)]) -> Result<Announcement, AnnounceError> {
    let get = |key: &str| {
        txt.iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .ok_or(AnnounceError::Invalid)
    };
    if get("v")? != PROTOCOL {
        return Err(AnnounceError::Version);
    }
    let short_fingerprint = get("f")?;
    if !is_short_fingerprint(short_fingerprint) {
        return Err(AnnounceError::Invalid);
    }
    let remaining_s = get("x")?.parse().map_err(|_| AnnounceError::Invalid)?;
    let random = base32::decode(get("r")?).map_err(|_| AnnounceError::Invalid)?;
    let window_random = random
        .as_slice()
        .try_into()
        .map_err(|_| AnnounceError::Invalid)?;
    Ok(Announcement {
        short_fingerprint: short_fingerprint.to_owned(),
        remaining_s,
        window_random,
    })
}

#[cfg(test)]
mod tests {
    use super::{AnnounceError, Announcement, from_txt, to_txt};

    fn sample() -> Announcement {
        Announcement {
            short_fingerprint: "7F3A".to_owned(),
            remaining_s: 95,
            window_random: [0xab; 16],
        }
    }

    #[test]
    fn an_announcement_survives_the_txt_record() {
        assert_eq!(from_txt(&to_txt(&sample())), Ok(sample()));
    }

    #[test]
    fn the_txt_record_holds_no_names_ids_or_codes() {
        let txt = to_txt(&sample());
        let keys: Vec<&str> = txt.iter().map(|(k, _)| k.as_str()).collect();

        assert_eq!(keys, ["v", "f", "x", "r"]);
    }

    #[test]
    fn records_from_other_versions_or_with_bad_values_are_ignored() {
        let good = to_txt(&sample());
        let with = |key: &str, value: &str| {
            good.iter()
                .map(|(k, v)| {
                    let v = if k == key {
                        value.to_owned()
                    } else {
                        v.clone()
                    };
                    (k.clone(), v)
                })
                .collect::<Vec<_>>()
        };
        let without = |key: &str| {
            good.iter()
                .filter(|(k, _)| k != key)
                .cloned()
                .collect::<Vec<_>>()
        };

        assert_eq!(from_txt(&with("v", "2")), Err(AnnounceError::Version));
        assert_eq!(from_txt(&with("f", "XYZ")), Err(AnnounceError::Invalid));
        assert_eq!(from_txt(&with("x", "soon")), Err(AnnounceError::Invalid));
        assert_eq!(from_txt(&with("r", "AAAA")), Err(AnnounceError::Invalid));
        assert_eq!(from_txt(&with("r", "!!")), Err(AnnounceError::Invalid));
        assert_eq!(from_txt(&without("r")), Err(AnnounceError::Invalid));
        assert_eq!(from_txt(&without("v")), Err(AnnounceError::Invalid));
    }
}
