//! Announcing and finding pairing windows and sync devices with mDNS on the desktop systems.
//!
//! A small responder and browser of this crate's own, for `_supercy-pair._tcp` and `_supercy._tcp` only.
//! Only the cards chosen by [`super::interfaces::eligible`] send and receive, and a packet is read only when it
//! came from port 5353 on the link of the card it arrived on, to the mDNS group, with the TTL of 255 that no
//! router leaves (where the system reports it). Answers go only to the mDNS group on the card the question
//! came in on, never to a unicast address, hold only that card's addresses, and are given only for this
//! device's own names. The instance name and the host name are a random label made for each window or
//! registration, never the computer's own name. A found window or device is kept only with addresses on the
//! link of one of this device's cards.

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod cmsg;
mod engine;
mod filter;
mod records;
mod socket;
mod wire;

use std::fmt::Write as _;
use std::net::IpAddr;

use tokio::sync::{Mutex, mpsc};

use self::engine::{FOUND_QUEUE, Role, Running};
use self::records::{Cache, Resolved, Service};
use self::wire::Name;
use super::announce::{Announcement, FoundWindow, SERVICE_TYPE, from_txt, to_txt};
use super::interfaces::{Eligible, peer_is_on_link};
use crate::session::advert::{Registration, SYNC_SERVICE_TYPE, SyncAdvert, to_txt as sync_txt};
use crate::session::directory::FoundPeer;
use crate::transport::Route;

const LABEL_BYTES: usize = 6;

/// Why discovery could not run.
#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    /// No card can be used (`NO_ELIGIBLE_INTERFACE`).
    #[error("there is no usable local network connection")]
    NoInterface,
    /// The mDNS sockets could not be opened.
    #[error("local network discovery failed")]
    Mdns(#[from] std::io::Error),
    /// No random bytes for the names.
    #[error("the system random number generator is unavailable")]
    Random,
}

/// A random label for one window, used as the instance name and as the host name.
///
/// # Errors
///
/// Returns [`DiscoveryError::Random`] when the system has no random bytes.
pub fn random_label() -> Result<String, DiscoveryError> {
    let mut bytes = [0u8; LABEL_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| DiscoveryError::Random)?;
    Ok(bytes.iter().fold(String::from("w-"), |mut name, b| {
        // Writing to a String cannot fail.
        let _ = write!(name, "{b:02x}");
        name
    }))
}

fn invalid(error: wire::WireError) -> DiscoveryError {
    DiscoveryError::Mdns(std::io::Error::new(std::io::ErrorKind::InvalidInput, error))
}

/// Announces `txt` for the instance `names.0` of `service_type` on the host `names.1` at `port`.
fn announce(
    eligible: &[Eligible],
    service_type: &str,
    names: (&str, &str),
    port: u16,
    txt: Vec<(String, String)>,
) -> Result<Running, DiscoveryError> {
    if eligible.is_empty() {
        return Err(DiscoveryError::NoInterface);
    }
    let service = Service::new(service_type, names.0, names.1, port, txt).map_err(invalid)?;
    Ok(engine::start(eligible, Role::Announce(service))?)
}

/// Searches for `service_type`; resolved instances arrive on the receiver.
fn browse(
    eligible: &[Eligible],
    service_type: &str,
) -> Result<(Running, Mutex<mpsc::Receiver<Resolved>>), DiscoveryError> {
    if eligible.is_empty() {
        return Err(DiscoveryError::NoInterface);
    }
    let name = Name::parse(service_type).map_err(invalid)?;
    let (found, events) = mpsc::channel(FOUND_QUEUE);
    let running = engine::start(eligible, Role::Browse(Cache::new(name), found))?;
    Ok((running, Mutex::new(events)))
}

/// The addresses of a found instance on the link of one of `eligible`, sorted.
fn on_link(eligible: &[Eligible], resolved: &Resolved) -> Vec<(IpAddr, Option<u32>)> {
    let mut addrs: Vec<(IpAddr, Option<u32>)> = resolved
        .addrs
        .iter()
        .copied()
        .filter(|(addr, scope)| eligible.iter().any(|e| peer_is_on_link(e, *addr, *scope)))
        .collect();
    addrs.sort();
    addrs
}

/// An open window's announcement; it says goodbye and stops when dropped.
pub struct Advertiser {
    _running: Running,
}

impl Advertiser {
    /// Announces `announcement` for a window listening on `port` at the eligible addresses.
    ///
    /// # Errors
    ///
    /// Returns [`DiscoveryError`].
    pub fn start(
        eligible: &[Eligible],
        port: u16,
        announcement: &Announcement,
    ) -> Result<Self, DiscoveryError> {
        if eligible.is_empty() {
            return Err(DiscoveryError::NoInterface);
        }
        let label = random_label()?;
        let running = announce(
            eligible,
            SERVICE_TYPE,
            (&label, &label),
            port,
            to_txt(announcement),
        )?;
        Ok(Self { _running: running })
    }
}

/// Searching for windows; stops when dropped.
pub struct Browser {
    _running: Running,
    events: Mutex<mpsc::Receiver<Resolved>>,
    eligible: Vec<Eligible>,
}

impl Browser {
    /// Starts searching on the eligible cards.
    ///
    /// # Errors
    ///
    /// Returns [`DiscoveryError`].
    pub fn start(eligible: &[Eligible]) -> Result<Self, DiscoveryError> {
        let (running, events) = browse(eligible, SERVICE_TYPE)?;
        Ok(Self {
            _running: running,
            events,
            eligible: eligible.to_vec(),
        })
    }

    /// The next window found, skipping records that are malformed or not on this device's links. `None` when
    /// the search ended.
    pub async fn next(&self) -> Option<FoundWindow> {
        loop {
            let resolved = self.events.lock().await.recv().await?;
            if let Some(found) = self.found(&resolved) {
                return Some(found);
            }
        }
    }

    fn found(&self, resolved: &Resolved) -> Option<FoundWindow> {
        let announcement = from_txt(&resolved.txt).ok()?;
        let addrs = on_link(&self.eligible, resolved);
        (!addrs.is_empty()).then_some(FoundWindow {
            announcement,
            route: Route::Lan {
                addrs,
                port: resolved.port,
            },
            fallbacks: Vec::new(),
        })
    }
}

/// Sync's announcement (`_supercy._tcp`) with the registration's random instance and host names; it says
/// goodbye and stops when dropped.
pub struct SyncAdvertiser {
    _running: Running,
}

impl SyncAdvertiser {
    /// Announces `advert` for `registration`, listening on `port` at the eligible addresses.
    ///
    /// # Errors
    ///
    /// Returns [`DiscoveryError`].
    pub fn start(
        eligible: &[Eligible],
        port: u16,
        registration: &Registration,
        advert: &SyncAdvert,
    ) -> Result<Self, DiscoveryError> {
        let running = announce(
            eligible,
            SYNC_SERVICE_TYPE,
            (&registration.instance, &registration.host),
            port,
            sync_txt(advert),
        )?;
        Ok(Self { _running: running })
    }
}

/// Searching for sync announcements; stops when dropped.
pub struct SyncBrowser {
    _running: Running,
    events: Mutex<mpsc::Receiver<Resolved>>,
    eligible: Vec<Eligible>,
}

impl SyncBrowser {
    /// Starts searching on the eligible cards.
    ///
    /// # Errors
    ///
    /// Returns [`DiscoveryError`].
    pub fn start(eligible: &[Eligible]) -> Result<Self, DiscoveryError> {
        let (running, events) = browse(eligible, SYNC_SERVICE_TYPE)?;
        Ok(Self {
            _running: running,
            events,
            eligible: eligible.to_vec(),
        })
    }

    /// The next announcement with addresses on this device's links; `None` when the search ended.
    pub async fn next(&self) -> Option<FoundPeer> {
        loop {
            let resolved = self.events.lock().await.recv().await?;
            let addrs = on_link(&self.eligible, &resolved);
            if !addrs.is_empty() {
                return Some(FoundPeer {
                    instance: resolved.instance,
                    txt: resolved.txt,
                    addrs,
                    port: resolved.port,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;
    use std::time::Duration;

    use super::records::Resolved;
    use super::{Advertiser, Browser, DiscoveryError, on_link, random_label};
    use crate::lan::announce::Announcement;
    use crate::lan::interfaces::{Eligible, eligible};
    use crate::lan::system::system_interfaces;
    use crate::transport::Route;

    fn announcement() -> Announcement {
        Announcement {
            remaining_s: 60,
            window_random: [7; 16],
        }
    }

    #[test]
    fn nothing_starts_without_an_eligible_card() {
        assert!(matches!(
            Advertiser::start(&[], 45_123, &announcement()),
            Err(DiscoveryError::NoInterface)
        ));
        assert!(matches!(
            Browser::start(&[]),
            Err(DiscoveryError::NoInterface)
        ));
    }

    #[test]
    fn each_window_gets_its_own_random_label() {
        let (first, second) = (random_label().unwrap(), random_label().unwrap());

        assert_ne!(first, second);
        assert!(first.starts_with("w-") && first.len() == 14, "{first}");
    }

    #[test]
    fn only_addresses_on_this_devices_links_are_kept() {
        let cards = [Eligible {
            interface: "en0".to_owned(),
            index: 4,
            addr: IpAddr::from([192, 168, 1, 10]),
            prefix: 24,
        }];
        let resolved = Resolved {
            instance: "w-1._supercy-pair._tcp.local.".to_owned(),
            txt: Vec::new(),
            addrs: vec![
                (IpAddr::from([10, 9, 9, 9]), None),
                (IpAddr::from([192, 168, 1, 30]), None),
                (IpAddr::from([8, 8, 8, 8]), None),
            ],
            port: 1,
        };

        assert_eq!(
            on_link(&cards, &resolved),
            vec![(IpAddr::from([192, 168, 1, 30]), None)]
        );
    }

    /// Needs a real local network with multicast; containers and CI runners have none. Run by hand with
    /// `--ignored`.
    #[tokio::test]
    #[ignore = "needs a local network with multicast"]
    async fn a_window_announced_here_is_found_here() {
        let cards = eligible(&system_interfaces());
        let advertiser = Advertiser::start(&cards, 45_123, &announcement()).unwrap();
        let browser = Browser::start(&cards).unwrap();

        let found = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let found = browser.next().await.unwrap();
                if found.announcement == announcement() {
                    return found;
                }
            }
        })
        .await
        .unwrap();

        assert!(matches!(found.route, Route::Lan { port: 45_123, .. }));
        drop((advertiser, browser));
    }
}
