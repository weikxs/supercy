//! Which network each network card is on, as sync is told (H7, T23).
//!
//! Windows 11 24H2 and later only give the Wi-Fi name (SSID) to apps the person allowed to use
//! their location, and Supercy does not ask for that. So a network is known by its card and its
//! default gateway's hardware address, and the SSID is never reported. Cards whose network
//! Windows files as "Public" are left out entirely, and so are cards whose category is unknown:
//! sync must never listen on a public network (T23).

use std::collections::BTreeMap;
use std::net::IpAddr;

use cy_ffi::NetworkObservation;

/// Bytes of an Ethernet hardware address.
const MAC_LEN: usize = 6;

/// How Windows files a network (`NLM_NETWORK_CATEGORY`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    /// "Public": a café, a hotel, an airport. Sync never uses it.
    Public,
    /// "Private": a home or a trusted network.
    Private,
    /// A network with a domain controller.
    Domain,
}

impl Category {
    /// The category of an `NLM_NETWORK_CATEGORY` value; values a newer Windows may add count as
    /// public, so they are left out.
    #[must_use]
    pub fn from_value(value: i32) -> Self {
        match value {
            1 => Self::Private,
            2 => Self::Domain,
            _ => Self::Public,
        }
    }
}

/// A connected network card and the category of its network.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Connection {
    /// The card's name, as [`guid_name`] writes its adapter id.
    pub interface: String,
    /// Its network's category.
    pub category: Category,
}

/// A default route: the gateway a card sends to for everything else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    /// The card's name.
    pub interface: String,
    /// The gateway's address; unspecified for an on-link default route.
    pub gateway: IpAddr,
    /// The route's metric (lower is preferred).
    pub metric: u32,
}

/// A neighbour the card knows, with its hardware address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Neighbor {
    /// The card's name.
    pub interface: String,
    /// The neighbour's address.
    pub address: IpAddr,
    /// Its hardware address.
    pub mac: Vec<u8>,
    /// The entry is usable (reachable, stale or permanent; not unreachable or incomplete).
    pub usable: bool,
}

/// A card's name as the core knows it: its adapter id in braces, upper case
/// (`{4D36E972-E325-11CE-BFC1-08002BE10318}`), as Windows names adapters.
#[must_use]
pub fn guid_name(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> String {
    format!(
        "{{{data1:08X}-{data2:04X}-{data3:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        data4[0], data4[1], data4[2], data4[3], data4[4], data4[5], data4[6], data4[7]
    )
}

/// The observations to report: one per card with a default route whose network is not public,
/// with the gateway's hardware address when it is known (never the SSID; see the module notes).
/// IPv4 routes are preferred, then the lowest metric.
#[must_use]
pub fn observations(
    routes: &[Route],
    neighbors: &[Neighbor],
    connections: &[Connection],
) -> Vec<NetworkObservation> {
    let mut best: BTreeMap<&str, &Route> = BTreeMap::new();
    for route in routes {
        let allowed = connections.iter().any(|connection| {
            connection.interface.eq_ignore_ascii_case(&route.interface)
                && connection.category != Category::Public
        });
        if !allowed {
            continue;
        }
        let better = best
            .get(route.interface.as_str())
            .is_none_or(|current| rank(route) < rank(current));
        if better {
            best.insert(route.interface.as_str(), route);
        }
    }
    best.into_values()
        .map(|route| NetworkObservation {
            interface: route.interface.clone(),
            ssid: None,
            gateway_mac: gateway_mac(route, neighbors),
        })
        .collect()
}

/// How a route ranks for its card: IPv4 first, then the lowest metric.
fn rank(route: &Route) -> (bool, u32) {
    (!route.gateway.is_ipv4(), route.metric)
}

/// The hardware address of `route`'s gateway, from a usable neighbour entry on the same card.
fn gateway_mac(route: &Route, neighbors: &[Neighbor]) -> Option<Vec<u8>> {
    if route.gateway.is_unspecified() {
        return None;
    }
    neighbors
        .iter()
        .find(|neighbor| {
            neighbor.usable
                && neighbor.address == route.gateway
                && neighbor.interface.eq_ignore_ascii_case(&route.interface)
                && is_hardware_address(&neighbor.mac)
        })
        .map(|neighbor| neighbor.mac.clone())
}

/// Whether `mac` is a real Ethernet address: six bytes, not all zero, not broadcast.
#[must_use]
pub fn is_hardware_address(mac: &[u8]) -> bool {
    mac.len() == MAC_LEN
        && mac.iter().any(|byte| *byte != 0)
        && mac.iter().any(|byte| *byte != 0xFF)
}

/// Whether the connected networks or their categories differ between two reads, in any order.
/// A network switched from "Private" to "Public" changes no card or route, so only this tells
/// sync to stop listening there (T23). A read that failed (`None`) differs from one that worked.
#[must_use]
pub fn connections_changed(before: Option<&[Connection]>, now: Option<&[Connection]>) -> bool {
    let sorted = |connections: &[Connection]| {
        let mut sorted = connections.to_vec();
        sorted.sort_unstable();
        sorted
    };
    match (before, now) {
        (Some(before), Some(now)) => sorted(before) != sorted(now),
        (None, None) => false,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    const WIRED: &str = "{4D36E972-E325-11CE-BFC1-08002BE10318}";
    const WIFI: &str = "{00000000-0000-0000-0000-0000000000AB}";
    const CAFE: &str = "{00000000-0000-0000-0000-0000000000CD}";
    const GATEWAY: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1));
    const DEMO_MAC: [u8; 6] = [0x02, 0x00, 0x5E, 0x10, 0x00, 0x01];

    fn route(interface: &str, gateway: IpAddr, metric: u32) -> Route {
        Route {
            interface: interface.into(),
            gateway,
            metric,
        }
    }

    fn neighbor(interface: &str, address: IpAddr, mac: &[u8], usable: bool) -> Neighbor {
        Neighbor {
            interface: interface.into(),
            address,
            mac: mac.to_vec(),
            usable,
        }
    }

    fn connection(interface: &str, category: Category) -> Connection {
        Connection {
            interface: interface.into(),
            category,
        }
    }

    #[test]
    fn adapter_ids_are_written_as_windows_names_adapters() {
        let name = guid_name(
            0x4D36_E972,
            0xE325,
            0x11CE,
            [0xBF, 0xC1, 0x08, 0x00, 0x2B, 0xE1, 0x03, 0x18],
        );
        assert_eq!(name, WIRED);
    }

    #[test]
    fn a_category_change_is_noticed_in_any_order() {
        let home = [
            connection(WIRED, Category::Private),
            connection(WIFI, Category::Domain),
        ];
        let reordered = [home[1].clone(), home[0].clone()];
        let now_public = [
            connection(WIRED, Category::Public),
            connection(WIFI, Category::Domain),
        ];
        assert!(!connections_changed(Some(&home[..]), Some(&reordered[..])));
        assert!(connections_changed(Some(&home[..]), Some(&now_public[..])));
        assert!(connections_changed(Some(&home[..]), Some(&home[..1])));
        assert!(connections_changed(Some(&home[..]), None));
        assert!(connections_changed(None, Some(&home[..])));
        assert!(!connections_changed(None, None));
    }

    #[test]
    fn categories_from_windows_values() {
        assert_eq!(Category::from_value(0), Category::Public);
        assert_eq!(Category::from_value(1), Category::Private);
        assert_eq!(Category::from_value(2), Category::Domain);
        assert_eq!(Category::from_value(7), Category::Public);
    }

    #[test]
    fn a_private_network_is_known_by_its_card_and_gateway_never_its_name() {
        let routes = [route(WIRED, GATEWAY, 25)];
        let neighbors = [neighbor(&WIRED.to_lowercase(), GATEWAY, &DEMO_MAC, true)];
        let connections = [connection(WIRED, Category::Private)];
        let seen = observations(&routes, &neighbors, &connections);
        assert_eq!(
            seen,
            [NetworkObservation {
                interface: WIRED.into(),
                ssid: None,
                gateway_mac: Some(DEMO_MAC.to_vec()),
            }]
        );
    }

    #[test]
    fn public_and_unknown_networks_are_left_out() {
        let routes = [
            route(CAFE, GATEWAY, 10),
            route(WIFI, GATEWAY, 10),
            route(WIRED, GATEWAY, 10),
        ];
        let connections = [
            connection(CAFE, Category::Public),
            connection(WIRED, Category::Domain),
        ];
        let seen = observations(&routes, &[], &connections);
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].interface, WIRED);
        assert_eq!(seen[0].gateway_mac, None);
    }

    #[test]
    fn ipv4_and_low_metrics_win_and_unusable_neighbours_do_not_count() {
        let v6 = IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1));
        let other = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 254));
        let routes = [
            route(WIFI, v6, 1),
            route(WIFI, other, 50),
            route(WIFI, GATEWAY, 35),
        ];
        let neighbors = [
            neighbor(WIFI, GATEWAY, &DEMO_MAC, false),
            neighbor(WIFI, v6, &DEMO_MAC, true),
        ];
        let connections = [connection(WIFI, Category::Private)];
        let seen = observations(&routes, &neighbors, &connections);
        assert_eq!(seen.len(), 1);
        assert_eq!(
            seen[0].gateway_mac, None,
            "the chosen gateway's entry is unusable"
        );
        let usable = [neighbor(WIFI, GATEWAY, &DEMO_MAC, true)];
        assert_eq!(
            observations(&routes, &usable, &connections)[0].gateway_mac,
            Some(DEMO_MAC.to_vec())
        );
    }

    #[test]
    fn on_link_routes_and_odd_addresses_give_no_gateway() {
        let unspecified = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
        let routes = [route(WIRED, unspecified, 5)];
        let neighbors = [neighbor(WIRED, unspecified, &DEMO_MAC, true)];
        let connections = [connection(WIRED, Category::Private)];
        assert_eq!(
            observations(&routes, &neighbors, &connections)[0].gateway_mac,
            None
        );
        assert!(is_hardware_address(&DEMO_MAC));
        assert!(!is_hardware_address(&[0; 6]));
        assert!(!is_hardware_address(&[0xFF; 6]));
        assert!(!is_hardware_address(&[1, 2, 3]));
    }
}
