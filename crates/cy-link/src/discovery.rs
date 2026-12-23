//! Opening a pairing window on the network and finding the windows other devices opened.
//!
//! [`Discovery::System`] uses the eligible network cards and mDNS; [`Discovery::Memory`] uses loopback and an
//! in-process directory of windows, so whole pairings run in tests without a network.

use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::lan::announce::{Announcement, FoundWindow};
use crate::lan::interfaces::Eligible;
use crate::lan::listen::Listeners;
use crate::session::NetworkObservation;
use crate::transport::{Acceptor, Route};

/// How long to search for windows by default.
pub const BROWSE: Duration = Duration::from_secs(30);
/// After the first window appears, how long to keep collecting others.
pub const BROWSE_SETTLE: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(50);
/// The most other records of one window kept.
const MAX_FALLBACKS: usize = 4;
const LOOPBACK_INDEX: u32 = 1;
const LOOPBACK_PREFIX: u8 = 8;

/// Why a window could not be opened or searched for. The code is stable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct LinkError {
    /// For example `NO_ELIGIBLE_INTERFACE`.
    pub code: &'static str,
    /// In English, for logs.
    pub message: String,
}

impl LinkError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn no_interface(message: impl Into<String>) -> Self {
        Self::new("NO_ELIGIBLE_INTERFACE", message)
    }
}

/// Where windows are announced and found.
#[derive(Clone)]
pub enum Discovery {
    /// The eligible network cards and mDNS.
    System,
    /// 127.0.0.1 only; windows are announced in this directory.
    Memory(WindowDirectory),
}

/// The in-memory stand-in for mDNS, shared by the devices of one test.
#[derive(Clone, Default)]
pub struct WindowDirectory(Arc<Mutex<Vec<FoundWindow>>>);

/// Keeps a window announced while alive.
enum Announced {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    System {
        _advertiser: crate::lan::mdns::Advertiser,
    },
    Memory(WindowDirectory, [u8; 16]),
}

impl Drop for Announced {
    fn drop(&mut self) {
        if let Self::Memory(directory, random) = self
            && let Ok(mut windows) = directory.0.lock()
        {
            windows.retain(|w| w.announcement.window_random != *random);
        }
    }
}

/// A window listening and announced, ready to take connections. Dropping it stops both.
pub struct OpenedWindow {
    /// The window's connections.
    pub acceptor: Acceptor,
    /// The addresses it listens on, for the QR code.
    pub addrs: Vec<Eligible>,
    /// Its port.
    pub port: u16,
}

impl Discovery {
    /// The addresses a window may listen on: the eligible cards the shell reported in `observed` (the same
    /// cards sync may use, so a card the shell leaves out, such as one on a public network, is never used).
    ///
    /// # Errors
    ///
    /// Returns `NO_ELIGIBLE_INTERFACE` when there is no usable local network.
    pub fn addresses(&self, observed: &[NetworkObservation]) -> Result<Vec<Eligible>, LinkError> {
        let addrs = match self {
            Self::System => reported(system_addresses(), observed),
            Self::Memory(_) => vec![Eligible {
                interface: "lo".to_owned(),
                index: LOOPBACK_INDEX,
                addr: IpAddr::from([127, 0, 0, 1]),
                prefix: LOOPBACK_PREFIX,
            }],
        };
        if addrs.is_empty() {
            return Err(LinkError::no_interface(
                "there is no usable local network connection (VPN and cellular connections are not used)",
            ));
        }
        Ok(addrs)
    }

    /// Listens on the eligible addresses of the cards in `observed` and announces `announcement`.
    ///
    /// # Errors
    ///
    /// Returns [`LinkError`] when there is no usable network or the window cannot listen or announce.
    pub async fn open(
        &self,
        announcement: &Announcement,
        observed: &[NetworkObservation],
    ) -> Result<OpenedWindow, LinkError> {
        let addrs = self.addresses(observed)?;
        let listeners = Listeners::bind(&addrs)
            .await
            .map_err(|_| LinkError::no_interface("the pairing window could not start listening"))?;
        let port = listeners.port();
        let announced = self.announce(&addrs, port, announcement)?;
        let mut acceptor = Acceptor::new();
        acceptor.add_lan(listeners);
        acceptor.hold(announced);
        Ok(OpenedWindow {
            acceptor,
            addrs,
            port,
        })
    }

    fn announce(
        &self,
        addrs: &[Eligible],
        port: u16,
        announcement: &Announcement,
    ) -> Result<Announced, LinkError> {
        match self {
            Self::System => system_announce(addrs, port, announcement),
            Self::Memory(directory) => {
                let found = FoundWindow {
                    announcement: announcement.clone(),
                    route: Route::Lan {
                        addrs: addrs.iter().map(|a| (a.addr, None)).collect(),
                        port,
                    },
                    fallbacks: Vec::new(),
                };
                if let Ok(mut windows) = directory.0.lock() {
                    windows.push(found);
                }
                Ok(Announced::Memory(
                    directory.clone(),
                    announcement.window_random,
                ))
            }
        }
    }

    /// The windows found within `limit` on the cards in `observed`; once one appears, others are collected for
    /// [`BROWSE_SETTLE`] more.
    ///
    /// # Errors
    ///
    /// Returns [`LinkError`] when the search cannot start.
    pub async fn browse(
        &self,
        limit: Duration,
        observed: &[NetworkObservation],
    ) -> Result<Vec<FoundWindow>, LinkError> {
        let source = self.source(observed)?;
        let mut found: Vec<FoundWindow> = Vec::new();
        let deadline = tokio::time::Instant::now() + limit;
        let mut settle: Option<tokio::time::Instant> = None;
        loop {
            let now = tokio::time::Instant::now();
            if now >= deadline || settle.is_some_and(|s| now >= s) {
                return Ok(found);
            }
            for window in source.poll().await {
                if note_window(&mut found, window) {
                    settle.get_or_insert(tokio::time::Instant::now() + BROWSE_SETTLE);
                }
            }
        }
    }

    fn source(&self, observed: &[NetworkObservation]) -> Result<Source, LinkError> {
        match self {
            Self::System => system_browser(&self.addresses(observed)?),
            Self::Memory(directory) => Ok(Source::Memory(directory.clone())),
        }
    }
}

/// The addresses of `eligible` whose card the shell reported in `observed`.
fn reported(eligible: Vec<Eligible>, observed: &[NetworkObservation]) -> Vec<Eligible> {
    eligible
        .into_iter()
        .filter(|addr| observed.iter().any(|seen| seen.interface == addr.interface))
        .collect()
}

/// Adds `window` to `found`; `true` when it is a window not seen before. A record of a known window that shares
/// an address and the port with one already noted (the same record, resolved again) adds its addresses there;
/// one from elsewhere — another device announcing the same window, possibly to hide the real one — is kept as
/// a fallback, so the joiner can try every address.
fn note_window(found: &mut Vec<FoundWindow>, window: FoundWindow) -> bool {
    let random = window.announcement.window_random;
    let Some(known) = found
        .iter_mut()
        .find(|f| f.announcement.window_random == random)
    else {
        found.push(window);
        return true;
    };
    for route in std::iter::once(window.route).chain(window.fallbacks) {
        if same_record(&known.route, &route) {
            merge_addresses(&mut known.route, route);
        } else if let Some(noted) = known
            .fallbacks
            .iter_mut()
            .find(|noted| same_record(noted, &route))
        {
            merge_addresses(noted, route);
        } else if known.fallbacks.len() < MAX_FALLBACKS {
            known.fallbacks.push(route);
        }
    }
    false
}

/// Whether two routes come from the same record: the same port and a shared address, or the same direct
/// transport.
fn same_record(a: &Route, b: &Route) -> bool {
    match (a, b) {
        (
            Route::Lan { addrs, port },
            Route::Lan {
                addrs: theirs,
                port: their_port,
            },
        ) => port == their_port && addrs.iter().any(|addr| theirs.contains(addr)),
        (Route::Direct { via, .. }, Route::Direct { via: theirs, .. }) => via == theirs,
        _ => false,
    }
}

/// Adds the addresses of `route` that `noted` lacks, after its own.
fn merge_addresses(noted: &mut Route, route: Route) {
    if let (Route::Lan { addrs, .. }, Route::Lan { addrs: theirs, .. }) = (noted, route) {
        for addr in theirs {
            if !addrs.contains(&addr) {
                addrs.push(addr);
            }
        }
    }
}

/// Where found windows come from.
enum Source {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    System(crate::lan::mdns::Browser),
    Memory(WindowDirectory),
}

impl Source {
    /// Windows seen within one poll interval.
    async fn poll(&self) -> Vec<FoundWindow> {
        match self {
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            Self::System(browser) => tokio::time::timeout(POLL, browser.next())
                .await
                .ok()
                .flatten()
                .into_iter()
                .collect(),
            Self::Memory(directory) => {
                tokio::time::sleep(POLL).await;
                directory.0.lock().map(|w| w.clone()).unwrap_or_default()
            }
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn system_addresses() -> Vec<Eligible> {
    crate::lan::interfaces::eligible(&crate::lan::system::system_interfaces())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn system_addresses() -> Vec<Eligible> {
    Vec::new()
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn system_announce(
    addrs: &[Eligible],
    port: u16,
    announcement: &Announcement,
) -> Result<Announced, LinkError> {
    crate::lan::mdns::Advertiser::start(addrs, port, announcement)
        .map(|advertiser| Announced::System {
            _advertiser: advertiser,
        })
        .map_err(|error| LinkError::no_interface(error.to_string()))
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn system_announce(_: &[Eligible], _: u16, _: &Announcement) -> Result<Announced, LinkError> {
    Err(LinkError::no_interface(
        "discovery is not available on this system",
    ))
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn system_browser(addrs: &[Eligible]) -> Result<Source, LinkError> {
    crate::lan::mdns::Browser::start(addrs)
        .map(Source::System)
        .map_err(|error| LinkError::no_interface(error.to_string()))
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn system_browser(_: &[Eligible]) -> Result<Source, LinkError> {
    Err(LinkError::no_interface(
        "discovery is not available on this system",
    ))
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;
    use std::time::Duration;

    use super::{Discovery, FoundWindow, MAX_FALLBACKS, WindowDirectory, note_window, reported};
    use crate::lan::announce::Announcement;
    use crate::lan::interfaces::Eligible;
    use crate::session::NetworkObservation;
    use crate::transport::Route;

    fn record(random: u8, last: &[u8], port: u16) -> FoundWindow {
        FoundWindow {
            announcement: announcement(random),
            route: Route::Lan {
                addrs: last
                    .iter()
                    .map(|n| (IpAddr::from([192, 168, 0, *n]), None))
                    .collect(),
                port,
            },
            fallbacks: Vec::new(),
        }
    }

    fn addrs(route: &Route) -> Vec<IpAddr> {
        match route {
            Route::Lan { addrs, .. } => addrs.iter().map(|(addr, _)| *addr).collect(),
            Route::Direct { .. } => Vec::new(),
        }
    }

    #[test]
    fn a_spoofed_record_of_a_window_cannot_hide_the_real_one() {
        let mut found = Vec::new();

        assert!(note_window(&mut found, record(1, &[66], 4000)), "the spoof");
        assert!(
            !note_window(&mut found, record(1, &[20], 4242)),
            "the real one"
        );
        assert!(
            !note_window(&mut found, record(1, &[20, 21], 4242)),
            "resolved again"
        );
        assert!(!note_window(&mut found, record(1, &[66], 4000)));
        assert!(note_window(&mut found, record(2, &[30], 4300)));

        assert_eq!(found.len(), 2, "one entry per window");
        assert_eq!(
            addrs(&found[0].route),
            vec![IpAddr::from([192, 168, 0, 66])]
        );
        assert_eq!(found[0].fallbacks.len(), 1);
        assert_eq!(
            addrs(&found[0].fallbacks[0]),
            vec![
                IpAddr::from([192, 168, 0, 20]),
                IpAddr::from([192, 168, 0, 21])
            ]
        );
        for n in 0..10 {
            note_window(&mut found, record(1, &[100 + n], 5000));
        }
        assert_eq!(found[0].fallbacks.len(), MAX_FALLBACKS);
    }

    fn announcement(random: u8) -> Announcement {
        Announcement {
            remaining_s: 60,
            window_random: [random; 16],
        }
    }

    #[tokio::test]
    async fn a_window_opened_in_memory_is_found_until_it_closes() {
        let discovery = Discovery::Memory(WindowDirectory::default());

        let opened = discovery.open(&announcement(1), &[]).await.unwrap();
        let found = discovery.browse(Duration::from_secs(5), &[]).await.unwrap();

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].announcement, announcement(1));
        assert!(opened.port > 0 && opened.addrs[0].addr.is_loopback());
        drop(opened);
        assert!(
            discovery
                .browse(Duration::from_millis(200), &[])
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn the_system_never_offers_loopback() {
        // A CI container may have no eligible card at all; then the error is the documented one.
        let observed: Vec<NetworkObservation> = super::system_addresses()
            .into_iter()
            .map(|card| seen(&card.interface))
            .collect();
        match Discovery::System.addresses(&observed) {
            Ok(addrs) => assert!(addrs.iter().all(|a| !a.addr.is_loopback())),
            Err(error) => assert_eq!(error.code, "NO_ELIGIBLE_INTERFACE"),
        }
    }

    fn seen(interface: &str) -> NetworkObservation {
        NetworkObservation {
            interface: interface.to_owned(),
            ssid: None,
            gateway_mac: None,
        }
    }

    #[test]
    fn a_window_uses_only_the_cards_the_shell_reported() {
        let card = |name: &str, last: u8| Eligible {
            interface: name.to_owned(),
            index: u32::from(last),
            addr: IpAddr::from([192, 168, last, 2]),
            prefix: 24,
        };
        let eligible = vec![card("wifi", 1), card("public", 2), card("wifi", 3)];

        let kept = reported(eligible, &[seen("wifi"), seen("other")]);

        assert_eq!(kept, vec![card("wifi", 1), card("wifi", 3)]);
        assert!(reported(vec![card("public", 2)], &[]).is_empty());
    }
}
