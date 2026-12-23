//! Announcing and finding pairing windows with mDNS on the desktop systems.
//!
//! Only the cards chosen by [`super::interfaces::eligible`] send and receive. The instance name and the host
//! name in the SRV record are a random label made for each window, never the computer's own name; the
//! announcement carries only the window's record. A found window is kept only with addresses on the link of
//! one of this device's cards.

use std::fmt::Write as _;
use std::net::IpAddr;

use mdns_sd::{IfKind, ResolvedService, ScopedIp, ServiceDaemon, ServiceEvent, ServiceInfo};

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
    /// The mDNS service failed.
    #[error("local network discovery failed")]
    Mdns(#[from] mdns_sd::Error),
    /// No random bytes for the names.
    #[error("the system random number generator is unavailable")]
    Random,
}

/// An mDNS daemon limited to the eligible cards.
pub(crate) fn daemon(eligible: &[Eligible]) -> Result<ServiceDaemon, DiscoveryError> {
    if eligible.is_empty() {
        return Err(DiscoveryError::NoInterface);
    }
    let daemon = ServiceDaemon::new()?;
    daemon.disable_interface(IfKind::All)?;
    let mut names: Vec<String> = eligible.iter().map(|e| e.interface.clone()).collect();
    names.sort();
    names.dedup();
    for name in names {
        daemon.enable_interface(IfKind::Name(name))?;
    }
    Ok(daemon)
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

/// An open window's announcement; it stops when dropped.
pub struct Advertiser {
    daemon: ServiceDaemon,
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
        let daemon = daemon(eligible)?;
        let label = random_label()?;
        let addrs: Vec<IpAddr> = eligible.iter().map(|e| e.addr).collect();
        let txt = to_txt(announcement);
        let properties: Vec<(&str, &str)> =
            txt.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let host = format!("{label}.local.");
        let info = ServiceInfo::new(
            SERVICE_TYPE,
            &label,
            &host,
            &addrs[..],
            port,
            &properties[..],
        )?;
        daemon.register(info)?;
        Ok(Self { daemon })
    }
}

impl Drop for Advertiser {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// Searching for windows; stops when dropped.
pub struct Browser {
    daemon: ServiceDaemon,
    events: mdns_sd::Receiver<ServiceEvent>,
    eligible: Vec<Eligible>,
}

impl Browser {
    /// Starts searching on the eligible cards.
    ///
    /// # Errors
    ///
    /// Returns [`DiscoveryError`].
    pub fn start(eligible: &[Eligible]) -> Result<Self, DiscoveryError> {
        let daemon = daemon(eligible)?;
        let events = daemon.browse(SERVICE_TYPE)?;
        Ok(Self {
            daemon,
            events,
            eligible: eligible.to_vec(),
        })
    }

    /// The next window found, skipping records that are malformed or not on this device's links. `None` when
    /// the search ended.
    pub async fn next(&self) -> Option<FoundWindow> {
        loop {
            match self.events.recv_async().await.ok()? {
                ServiceEvent::ServiceResolved(service) => {
                    if let Some(found) = self.found(&service) {
                        return Some(found);
                    }
                }
                ServiceEvent::SearchStopped(_) => return None,
                _ => {}
            }
        }
    }

    fn found(&self, service: &ResolvedService) -> Option<FoundWindow> {
        let announcement = from_txt(&txt_of(service)).ok()?;
        let addrs = on_link(&self.eligible, service);
        (!addrs.is_empty()).then_some(FoundWindow {
            announcement,
            route: Route::Lan {
                addrs,
                port: service.port,
            },
            fallbacks: Vec::new(),
        })
    }
}

/// The TXT record of a found service.
fn txt_of(service: &ResolvedService) -> Vec<(String, String)> {
    service
        .txt_properties
        .iter()
        .map(|p| (p.key().to_owned(), p.val_str().to_owned()))
        .collect()
}

/// The addresses of a found service on the link of one of `eligible`, sorted.
fn on_link(eligible: &[Eligible], service: &ResolvedService) -> Vec<(IpAddr, Option<u32>)> {
    let mut addrs: Vec<(IpAddr, Option<u32>)> = service
        .addresses
        .iter()
        .map(|scoped| {
            let scope = match scoped {
                ScopedIp::V6(v6) => Some(v6.scope_id().index),
                _ => None,
            };
            (scoped.to_ip_addr(), scope)
        })
        .filter(|(addr, scope)| eligible.iter().any(|e| peer_is_on_link(e, *addr, *scope)))
        .collect();
    addrs.sort();
    addrs
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// Sync's announcement (`_supercy._tcp`) with the registration's random instance and host names; it stops
/// when dropped.
pub struct SyncAdvertiser {
    daemon: ServiceDaemon,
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
        let daemon = daemon(eligible)?;
        let addrs: Vec<IpAddr> = eligible.iter().map(|e| e.addr).collect();
        let txt = sync_txt(advert);
        let properties: Vec<(&str, &str)> =
            txt.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let host = format!("{}.local.", registration.host);
        let info = ServiceInfo::new(
            SYNC_SERVICE_TYPE,
            &registration.instance,
            &host,
            &addrs[..],
            port,
            &properties[..],
        )?;
        daemon.register(info)?;
        Ok(Self { daemon })
    }
}

impl Drop for SyncAdvertiser {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// Searching for sync announcements; stops when dropped.
pub struct SyncBrowser {
    daemon: ServiceDaemon,
    events: mdns_sd::Receiver<ServiceEvent>,
    eligible: Vec<Eligible>,
}

impl SyncBrowser {
    /// Starts searching on the eligible cards.
    ///
    /// # Errors
    ///
    /// Returns [`DiscoveryError`].
    pub fn start(eligible: &[Eligible]) -> Result<Self, DiscoveryError> {
        let daemon = daemon(eligible)?;
        let events = daemon.browse(SYNC_SERVICE_TYPE)?;
        Ok(Self {
            daemon,
            events,
            eligible: eligible.to_vec(),
        })
    }

    /// The next announcement with addresses on this device's links; `None` when the search ended.
    pub async fn next(&self) -> Option<FoundPeer> {
        loop {
            match self.events.recv_async().await.ok()? {
                ServiceEvent::ServiceResolved(service) => {
                    let addrs = on_link(&self.eligible, &service);
                    if !addrs.is_empty() {
                        return Some(FoundPeer {
                            instance: service.fullname.clone(),
                            txt: txt_of(&service),
                            addrs,
                            port: service.port,
                        });
                    }
                }
                ServiceEvent::SearchStopped(_) => return None,
                _ => {}
            }
        }
    }
}

impl Drop for SyncBrowser {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Advertiser, Browser, DiscoveryError, random_label};
    use crate::lan::announce::Announcement;
    use crate::lan::interfaces::eligible;
    use crate::lan::system::system_interfaces;
    use crate::transport::Route;

    #[test]
    fn nothing_starts_without_an_eligible_card() {
        let announcement = Announcement {
            short_fingerprint: "ABCD".to_owned(),
            remaining_s: 60,
            window_random: [7; 16],
        };

        assert!(matches!(
            Advertiser::start(&[], 45_123, &announcement),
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

    /// Needs a real local network with multicast; containers and CI runners have none. Run by hand with
    /// `--ignored`.
    #[tokio::test]
    #[ignore = "needs a local network with multicast"]
    async fn a_window_announced_here_is_found_here() {
        let cards = eligible(&system_interfaces());
        let announcement = Announcement {
            short_fingerprint: "ABCD".to_owned(),
            remaining_s: 60,
            window_random: [7; 16],
        };
        let advertiser = Advertiser::start(&cards, 45_123, &announcement).unwrap();
        let browser = Browser::start(&cards).unwrap();

        let found = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let found = browser.next().await.unwrap();
                if found.announcement == announcement {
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
