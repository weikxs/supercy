//! Announcing this device for sync and finding the others.
//!
//! [`SyncDiscovery::System`] uses the eligible network cards and mDNS; [`SyncDiscovery::Memory`] uses
//! loopback and an in-process [`SyncDirectory`], so whole sync sessions run in tests without a network.

use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::advert::{Registration, SyncAdvert, to_txt};
use crate::lan::interfaces::Eligible;

const LOOPBACK_INDEX: u32 = 1;
const LOOPBACK_PREFIX: u8 = 8;
/// The shortest interval between two reads of the in-memory directory.
const MIN_POLL: Duration = Duration::from_millis(1);
/// The card name of the loopback address [`SyncDiscovery::Memory`] uses.
pub const MEMORY_INTERFACE: &str = "lo";

/// An announcement as found: its record and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundPeer {
    /// The instance name.
    pub instance: String,
    /// The TXT record.
    pub txt: Vec<(String, String)>,
    /// The addresses, with IPv6 scopes.
    pub addrs: Vec<(IpAddr, Option<u32>)>,
    /// The port.
    pub port: u16,
}

/// The in-memory stand-in for mDNS, shared by the devices of one test.
#[derive(Debug, Clone, Default)]
pub struct SyncDirectory(Arc<Mutex<Vec<FoundPeer>>>);

impl SyncDirectory {
    /// Every announcement listed now.
    #[must_use]
    pub fn listed(&self) -> Vec<FoundPeer> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Lists an announcement, as another device (or someone replaying records) would.
    pub fn list(&self, found: FoundPeer) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(found);
    }

    fn unlist(&self, instance: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|found| found.instance != instance);
    }
}

/// Where sync announces and finds devices.
#[derive(Debug, Clone)]
pub enum SyncDiscovery {
    /// The eligible network cards and mDNS.
    System,
    /// 127.0.0.1 only, announced in this directory.
    Memory(SyncDirectory),
}

/// Keeps an announcement up while alive.
pub(crate) enum Advertised {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    System {
        _advertiser: crate::lan::mdns::SyncAdvertiser,
    },
    Memory(SyncDirectory, String),
}

impl Drop for Advertised {
    fn drop(&mut self) {
        if let Self::Memory(directory, instance) = self {
            directory.unlist(instance);
        }
    }
}

/// Where announcements come from.
pub(crate) enum Browse {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    System(crate::lan::mdns::SyncBrowser),
    Memory(SyncDirectory, tokio::time::Interval),
    Off,
}

impl Browse {
    /// The announcements found next: the whole directory once per poll interval in memory, each new record
    /// from mDNS. Never returns while off. Safe to cancel: the interval keeps its schedule.
    pub(crate) async fn next(&mut self) -> Vec<FoundPeer> {
        match self {
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            Self::System(browser) => match browser.next().await {
                Some(found) => vec![found],
                None => std::future::pending().await,
            },
            Self::Memory(directory, poll) => {
                poll.tick().await;
                directory.listed()
            }
            Self::Off => std::future::pending().await,
        }
    }
}

impl SyncDiscovery {
    /// The addresses sync may use before the network check: the eligible cards, or loopback in memory.
    #[must_use]
    pub fn addresses(&self) -> Vec<Eligible> {
        match self {
            Self::System => system_addresses(),
            Self::Memory(_) => vec![Eligible {
                interface: MEMORY_INTERFACE.to_owned(),
                index: LOOPBACK_INDEX,
                addr: IpAddr::from([127, 0, 0, 1]),
                prefix: LOOPBACK_PREFIX,
            }],
        }
    }

    /// Announces `advert` for `registration` on `addrs` and `port`; `None` when mDNS fails.
    pub(crate) fn advertise(
        &self,
        addrs: &[Eligible],
        port: u16,
        registration: &Registration,
        advert: &SyncAdvert,
    ) -> Option<Advertised> {
        match self {
            Self::System => system_advertise(addrs, port, registration, advert),
            Self::Memory(directory) => {
                directory.list(FoundPeer {
                    instance: registration.instance.clone(),
                    txt: to_txt(advert),
                    addrs: addrs.iter().map(|a| (a.addr, None)).collect(),
                    port,
                });
                Some(Advertised::Memory(
                    directory.clone(),
                    registration.instance.clone(),
                ))
            }
        }
    }

    /// Starts finding announcements on `addrs`, reading the in-memory directory every `poll`; off when there
    /// are no addresses.
    pub(crate) fn browse(&self, addrs: &[Eligible], poll: Duration) -> Browse {
        if addrs.is_empty() {
            return Browse::Off;
        }
        match self {
            Self::System => system_browse(addrs),
            Self::Memory(directory) => {
                Browse::Memory(directory.clone(), tokio::time::interval(poll.max(MIN_POLL)))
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
fn system_advertise(
    addrs: &[Eligible],
    port: u16,
    registration: &Registration,
    advert: &SyncAdvert,
) -> Option<Advertised> {
    crate::lan::mdns::SyncAdvertiser::start(addrs, port, registration, advert)
        .map(|advertiser| Advertised::System {
            _advertiser: advertiser,
        })
        .map_err(|error| tracing::warn!(%error, "could not announce sync"))
        .ok()
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn system_advertise(
    _: &[Eligible],
    _: u16,
    _: &Registration,
    _: &SyncAdvert,
) -> Option<Advertised> {
    None
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn system_browse(addrs: &[Eligible]) -> Browse {
    crate::lan::mdns::SyncBrowser::start(addrs).map_or_else(
        |error| {
            tracing::warn!(%error, "could not search for sync devices");
            Browse::Off
        },
        Browse::System,
    )
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn system_browse(_: &[Eligible]) -> Browse {
    Browse::Off
}
