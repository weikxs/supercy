//! Which networks sync may use.
//!
//! Private addresses include café, hotel and office networks, so sync listens and announces only on networks
//! the person approved (or paired on). A network is named by a [`NetworkId`]: a keyed BLAKE3 hash of its
//! name (SSID) and its gateway's hardware address, under a key that never leaves this device, so the stored
//! list of approved networks says nothing to anyone else.
//!
//! cy-link cannot read network names portably: the platform shell reports, for each card, the raw values in
//! a [`NetworkObservation`]. On Windows the shell must leave out cards whose network category is "Public", so
//! sync never listens there even when the network was approved before.

use std::collections::BTreeSet;
use std::fmt;
use std::net::IpAddr;

use zeroize::Zeroizing;

use super::SyncError;
use crate::lan::interfaces::Eligible;

/// The longest network name, in bytes (IEEE 802.11).
pub const MAX_SSID_LEN: usize = 32;
const NETWORK_CONTEXT: &[u8] = b"supercy network v1";

/// The key that names networks on this device. Never log it.
#[derive(Clone)]
pub struct NetworkKey(Zeroizing<[u8; 32]>);

impl NetworkKey {
    /// A new random key.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Random`] when the system has no random bytes.
    pub fn generate() -> Result<Self, SyncError> {
        let mut key = Zeroizing::new([0u8; 32]);
        getrandom::fill(key.as_mut()).map_err(|_| SyncError::Random)?;
        Ok(Self(key))
    }

    /// The key stored earlier with [`Self::to_bytes`].
    #[must_use]
    pub fn from_bytes(bytes: &[u8; 32]) -> Self {
        Self(Zeroizing::new(*bytes))
    }

    /// The key, for the system keystore.
    #[must_use]
    pub fn to_bytes(&self) -> Zeroizing<[u8; 32]> {
        self.0.clone()
    }

    /// The id of the network `observation` describes; `None` when it names no network (no name and no
    /// gateway) or the name is longer than [`MAX_SSID_LEN`].
    #[must_use]
    pub fn identify(&self, observation: &NetworkObservation) -> Option<NetworkId> {
        let ssid = observation.ssid.as_deref().filter(|s| !s.is_empty());
        if ssid.is_none() && observation.gateway_mac.is_none() {
            return None;
        }
        let ssid = ssid.unwrap_or_default();
        let ssid_len = u8::try_from(ssid.len())
            .ok()
            .filter(|len| usize::from(*len) <= MAX_SSID_LEN)?;
        let mut hasher = blake3::Hasher::new_keyed(&self.0);
        hasher.update(NETWORK_CONTEXT);
        hasher.update(&[ssid_len]);
        hasher.update(ssid);
        if let Some(mac) = observation.gateway_mac {
            hasher.update(&[1]);
            hasher.update(&mac);
        } else {
            hasher.update(&[0]);
        }
        Some(NetworkId(*hasher.finalize().as_bytes()))
    }
}

impl fmt::Debug for NetworkKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NetworkKey(…)")
    }
}

/// What the platform shell knows about the network of one card.
#[derive(Clone, PartialEq, Eq)]
pub struct NetworkObservation {
    /// The card's system name, as in [`crate::lan::interfaces::Interface::name`].
    pub interface: String,
    /// The Wi-Fi network name; `None` on wired networks or when unknown.
    pub ssid: Option<Vec<u8>>,
    /// The hardware address of the default gateway on this card; `None` when unknown.
    pub gateway_mac: Option<[u8; 6]>,
}

impl fmt::Debug for NetworkObservation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The network name and gateway can identify a place; they are not shown.
        f.debug_struct("NetworkObservation")
            .field("interface", &self.interface)
            .finish_non_exhaustive()
    }
}

/// A network, named by [`NetworkKey::identify`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NetworkId(pub [u8; 32]);

/// The networks sync may use. A value: changes return a new set, which the layer above stores.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApprovedNetworks(BTreeSet<NetworkId>);

impl ApprovedNetworks {
    /// No network approved.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The set with `network` approved.
    #[must_use]
    pub fn approving(&self, network: NetworkId) -> Self {
        let mut set = self.0.clone();
        set.insert(network);
        Self(set)
    }

    /// The set without `network`.
    #[must_use]
    pub fn revoking(&self, network: NetworkId) -> Self {
        let mut set = self.0.clone();
        set.remove(&network);
        Self(set)
    }

    /// Whether `network` is approved.
    #[must_use]
    pub fn contains(&self, network: NetworkId) -> bool {
        self.0.contains(&network)
    }

    /// The approved networks.
    #[must_use]
    pub fn networks(&self) -> Vec<NetworkId> {
        self.0.iter().copied().collect()
    }
}

/// The addresses in `eligible` whose card is on an approved network.
#[must_use]
pub fn approved_addresses(
    eligible: &[Eligible],
    observations: &[NetworkObservation],
    key: &NetworkKey,
    approved: &ApprovedNetworks,
) -> Vec<Eligible> {
    eligible
        .iter()
        .filter(|addr| {
            observations.iter().any(|seen| {
                seen.interface == addr.interface
                    && key.identify(seen).is_some_and(|id| approved.contains(id))
            })
        })
        .cloned()
        .collect()
}

/// Whether a session whose local end is `local` runs on one of the `approved` addresses; an unknown local
/// address is not.
#[must_use]
pub fn on_approved_network(local: Option<IpAddr>, approved: &[Eligible]) -> bool {
    local.is_some_and(|local| approved.iter().any(|addr| addr.addr == local))
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::{
        ApprovedNetworks, MAX_SSID_LEN, NetworkKey, NetworkObservation, approved_addresses,
        on_approved_network,
    };
    use crate::lan::interfaces::Eligible;

    fn seen(interface: &str, ssid: Option<&[u8]>, mac: Option<[u8; 6]>) -> NetworkObservation {
        NetworkObservation {
            interface: interface.to_owned(),
            ssid: ssid.map(<[u8]>::to_vec),
            gateway_mac: mac,
        }
    }

    fn card(interface: &str, addr: [u8; 4]) -> Eligible {
        Eligible {
            interface: interface.to_owned(),
            index: 2,
            addr: IpAddr::from(addr),
            prefix: 24,
        }
    }

    #[test]
    fn a_network_id_depends_on_the_key_the_name_and_the_gateway() {
        let key = NetworkKey::generate().unwrap();
        let other_key = NetworkKey::generate().unwrap();
        let home = seen("en0", Some(b"Demo-Net"), Some([2, 0, 0, 0, 0, 1]));

        let id = key.identify(&home).unwrap();

        assert_eq!(
            NetworkKey::from_bytes(&key.to_bytes()).identify(&home),
            Some(id)
        );
        assert_ne!(other_key.identify(&home), Some(id));
        assert_ne!(
            key.identify(&seen("en0", Some(b"Demo-Net"), Some([2, 0, 0, 0, 0, 2]))),
            Some(id)
        );
        assert_ne!(
            key.identify(&seen("en0", Some(b"Demo-Net2"), Some([2, 0, 0, 0, 0, 1]))),
            Some(id)
        );
        assert!(
            key.identify(&seen("eth0", None, Some([2, 0, 0, 0, 0, 1])))
                .is_some()
        );
        assert_eq!(key.identify(&seen("en0", None, None)), None);
        assert_eq!(key.identify(&seen("en0", Some(b""), None)), None);
        assert_eq!(
            key.identify(&seen("en0", Some(&[b'a'; MAX_SSID_LEN + 1]), None)),
            None
        );
        assert_eq!(format!("{key:?}"), "NetworkKey(…)");
        assert!(!format!("{home:?}").contains("Demo-Net"));
    }

    #[test]
    fn only_cards_on_approved_networks_are_used() {
        let key = NetworkKey::generate().unwrap();
        let home = seen("en0", Some(b"Demo-Net"), Some([2, 0, 0, 0, 0, 1]));
        let cafe = seen("en1", Some(b"Demo-Cafe"), Some([2, 0, 0, 0, 0, 9]));
        let cards = [card("en0", [192, 168, 0, 20]), card("en1", [10, 0, 0, 7])];
        let approved = ApprovedNetworks::new().approving(key.identify(&home).unwrap());

        let used = approved_addresses(&cards, &[home.clone(), cafe], &key, &approved);

        assert_eq!(used, vec![cards[0].clone()]);
        assert_eq!(approved.networks().len(), 1);
        let revoked = approved.revoking(key.identify(&home).unwrap());
        assert!(approved_addresses(&cards, &[home], &key, &revoked).is_empty());
        assert!(approved_addresses(&cards, &[], &key, &approved).is_empty());
    }

    #[test]
    fn a_session_stays_only_while_its_local_address_is_approved() {
        let cards = [card("en0", [192, 168, 0, 20])];

        assert!(on_approved_network(
            Some(IpAddr::from([192, 168, 0, 20])),
            &cards
        ));
        assert!(!on_approved_network(
            Some(IpAddr::from([10, 0, 0, 7])),
            &cards
        ));
        assert!(!on_approved_network(
            Some(IpAddr::from([192, 168, 0, 20])),
            &[]
        ));
        assert!(!on_approved_network(None, &cards));
    }
}
