//! Which network each network card is on, as sync is told (H7, T23).
//!
//! A network is known as the core expects it: by the card's kernel name (`wlp2s0`, `eth0`, as the
//! core lists the cards), the Wi-Fi name (SSID) when `NetworkManager` reports one, and the default
//! gateway's hardware address. The core keeps only keyed hashes of the SSID and the gateway's
//! address. Wired networks have no SSID, as on macOS and Windows, which never report one.
//!
//! The kernel's own tables are read: the default IPv4 routes from `/proc/net/route` and the
//! gateway's hardware address from the ARP table, `/proc/net/arp`. Without `NetworkManager` a Wi-Fi
//! network is known by its gateway only, as on the other systems.
//!
//! Linux has no "Public" network category like Windows, so nothing is left out here; sync still
//! listens and announces only on networks the person approved or paired on (T23).

use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use cy_ffi::NetworkObservation;

/// Bytes of an Ethernet hardware address.
const MAC_LEN: usize = 6;
/// The longest SSID (IEEE 802.11); the core refuses longer names.
pub const MAX_SSID_BYTES: usize = 32;
/// `RTF_UP`: the route is usable.
const RTF_UP: u32 = 0x1;
/// `RTF_GATEWAY`: the route goes through a gateway.
const RTF_GATEWAY: u32 = 0x2;
/// `ATF_COM`: the ARP entry is complete.
const ATF_COM: u32 = 0x2;

/// A default route: the gateway a card sends to for everything else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    /// The card's kernel name.
    pub interface: String,
    /// The gateway's address; unspecified for an on-link default route.
    pub gateway: Ipv4Addr,
    /// The route's metric (lower is preferred).
    pub metric: u32,
}

/// A neighbour the card knows, with its hardware address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Neighbor {
    /// The card's kernel name.
    pub interface: String,
    /// The neighbour's address.
    pub address: Ipv4Addr,
    /// Its hardware address.
    pub mac: Vec<u8>,
    /// The entry is complete.
    pub usable: bool,
}

/// The Wi-Fi network a card is connected to, as `NetworkManager` reports it.
#[derive(Clone, PartialEq, Eq)]
pub struct WifiName {
    /// The card's kernel name.
    pub interface: String,
    /// The network's name, as bytes (an SSID need not be UTF-8).
    pub ssid: Vec<u8>,
}

impl std::fmt::Debug for WifiName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The network's name can tell where the computer is; it is not shown.
        f.debug_struct("WifiName")
            .field("interface", &self.interface)
            .finish_non_exhaustive()
    }
}

/// The default IPv4 routes in `table`, the text of `/proc/net/route`: a header line, then one
/// route per line with hexadecimal addresses in the kernel's byte order.
#[must_use]
pub fn default_routes(table: &str) -> Vec<Route> {
    table.lines().skip(1).filter_map(default_route).collect()
}

fn default_route(line: &str) -> Option<Route> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let [
        interface,
        destination,
        gateway,
        flags,
        _refs,
        _uses,
        metric,
        mask,
        ..,
    ] = fields[..]
    else {
        return None;
    };
    let flags = u32::from_str_radix(flags, 16).ok()?;
    let is_default = hex_address(destination)? == Ipv4Addr::UNSPECIFIED
        && hex_address(mask)? == Ipv4Addr::UNSPECIFIED;
    if !is_default || flags & RTF_UP == 0 || interface.is_empty() {
        return None;
    }
    let gateway = if flags & RTF_GATEWAY == 0 {
        Ipv4Addr::UNSPECIFIED
    } else {
        hex_address(gateway)?
    };
    Some(Route {
        interface: interface.to_owned(),
        gateway,
        metric: metric.parse().ok()?,
    })
}

/// An address as `/proc/net/route` writes it: the four bytes in memory order, read as a number
/// of this machine and written in hexadecimal.
fn hex_address(text: &str) -> Option<Ipv4Addr> {
    let value = u32::from_str_radix(text, 16).ok()?;
    Some(Ipv4Addr::from(value.to_ne_bytes()))
}

/// The entries of `table`, the text of `/proc/net/arp`: a header line, then the address, the
/// hardware type, the flags, the hardware address, the mask and the card of each.
#[must_use]
pub fn neighbors(table: &str) -> Vec<Neighbor> {
    table.lines().skip(1).filter_map(neighbor).collect()
}

fn neighbor(line: &str) -> Option<Neighbor> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let [address, _kind, flags, mac, _mask, interface] = fields[..] else {
        return None;
    };
    let flags = u32::from_str_radix(flags.trim_start_matches("0x"), 16).ok()?;
    Some(Neighbor {
        interface: interface.to_owned(),
        address: address.parse().ok()?,
        mac: hardware_address(mac)?,
        usable: flags & ATF_COM != 0,
    })
}

/// The bytes of a hardware address written `aa:bb:cc:dd:ee:ff`.
fn hardware_address(text: &str) -> Option<Vec<u8>> {
    text.split(':')
        .map(|part| {
            (part.len() == 2)
                .then(|| u8::from_str_radix(part, 16).ok())
                .flatten()
        })
        .collect()
}

/// The observations to report: one per card with a default route, with its Wi-Fi name when it
/// has one and the gateway's hardware address when it is known. The lowest metric wins.
#[must_use]
pub fn observations(
    routes: &[Route],
    neighbors: &[Neighbor],
    wifi: &[WifiName],
) -> Vec<NetworkObservation> {
    let mut best: BTreeMap<&str, &Route> = BTreeMap::new();
    for route in routes {
        let better = best
            .get(route.interface.as_str())
            .is_none_or(|current| route.metric < current.metric);
        if better {
            best.insert(route.interface.as_str(), route);
        }
    }
    best.into_values()
        .map(|route| NetworkObservation {
            interface: route.interface.clone(),
            ssid: ssid(&route.interface, wifi),
            gateway_mac: gateway_mac(route, neighbors),
        })
        .collect()
}

/// The Wi-Fi name of `interface`, when it is one the core accepts (1 to 32 bytes).
fn ssid(interface: &str, wifi: &[WifiName]) -> Option<Vec<u8>> {
    wifi.iter()
        .find(|name| name.interface == interface)
        .map(|name| name.ssid.clone())
        .filter(|ssid| (1..=MAX_SSID_BYTES).contains(&ssid.len()))
}

/// The hardware address of `route`'s gateway, from a complete ARP entry on the same card.
fn gateway_mac(route: &Route, neighbors: &[Neighbor]) -> Option<Vec<u8>> {
    if route.gateway.is_unspecified() {
        return None;
    }
    neighbors
        .iter()
        .find(|neighbor| {
            neighbor.usable
                && neighbor.address == route.gateway
                && neighbor.interface == route.interface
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

#[cfg(test)]
mod tests {
    use super::*;

    const DEMO_MAC: [u8; 6] = [0x02, 0x00, 0x5E, 0x10, 0x00, 0x01];
    const ROUTE_HEADER: &str =
        "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT";
    const ARP_HEADER: &str =
        "IP address       HW type     Flags       HW address            Mask     Device";

    /// An address as `/proc/net/route` writes it on this machine.
    fn hex(address: [u8; 4]) -> String {
        format!("{:08X}", u32::from_ne_bytes(address))
    }

    fn route_line(interface: &str, gateway: [u8; 4], flags: u32, metric: u32) -> String {
        format!(
            "{interface}\t00000000\t{}\t{flags:04X}\t0\t0\t{metric}\t00000000\t0\t0\t0",
            hex(gateway)
        )
    }

    fn wifi(interface: &str, ssid: &[u8]) -> WifiName {
        WifiName {
            interface: interface.into(),
            ssid: ssid.to_vec(),
        }
    }

    #[test]
    fn default_routes_are_read_from_the_route_table() {
        let subnet = format!(
            "eth0\t{}\t00000000\t0001\t0\t0\t100\t{}\t0\t0\t0",
            hex([192, 0, 2, 0]),
            hex([255, 255, 255, 0])
        );
        let table = [
            ROUTE_HEADER.to_owned(),
            route_line("wlan0", [192, 0, 2, 1], 0x3, 600),
            subnet,
            route_line("eth0", [0, 0, 0, 0], 0x1, 100),
            route_line("down0", [192, 0, 2, 1], 0x2, 1),
            "short line".to_owned(),
        ]
        .join("\n");
        assert_eq!(
            default_routes(&table),
            [
                Route {
                    interface: "wlan0".into(),
                    gateway: Ipv4Addr::new(192, 0, 2, 1),
                    metric: 600,
                },
                Route {
                    interface: "eth0".into(),
                    gateway: Ipv4Addr::UNSPECIFIED,
                    metric: 100,
                },
            ]
        );
        assert!(default_routes("").is_empty());
    }

    #[test]
    fn the_arp_table_gives_hardware_addresses() {
        let table = [
            ARP_HEADER,
            "192.0.2.1        0x1         0x2         02:00:5e:10:00:01     *        wlan0",
            "192.0.2.7        0x1         0x0         00:00:00:00:00:00     *        wlan0",
            "192.0.2.9        0x1         0x2         02:00:5e:10            *        wlan0",
            "not an entry",
        ]
        .join("\n");
        let found = neighbors(&table);
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[0],
            Neighbor {
                interface: "wlan0".into(),
                address: Ipv4Addr::new(192, 0, 2, 1),
                mac: DEMO_MAC.to_vec(),
                usable: true,
            }
        );
        assert!(!found[1].usable);
    }

    #[test]
    fn a_network_is_known_by_its_card_name_and_gateway() {
        let routes = [
            Route {
                interface: "wlan0".into(),
                gateway: Ipv4Addr::new(192, 0, 2, 1),
                metric: 600,
            },
            Route {
                interface: "wlan0".into(),
                gateway: Ipv4Addr::new(192, 0, 2, 254),
                metric: 700,
            },
            Route {
                interface: "eth0".into(),
                gateway: Ipv4Addr::new(198, 51, 100, 1),
                metric: 100,
            },
        ];
        let neighbors = [
            Neighbor {
                interface: "wlan0".into(),
                address: Ipv4Addr::new(192, 0, 2, 1),
                mac: DEMO_MAC.to_vec(),
                usable: true,
            },
            Neighbor {
                interface: "eth0".into(),
                address: Ipv4Addr::new(198, 51, 100, 1),
                mac: DEMO_MAC.to_vec(),
                usable: false,
            },
        ];
        let seen = observations(&routes, &neighbors, &[wifi("wlan0", b"Demo Network")]);
        assert_eq!(
            seen,
            [
                NetworkObservation {
                    interface: "eth0".into(),
                    ssid: None,
                    gateway_mac: None,
                },
                NetworkObservation {
                    interface: "wlan0".into(),
                    ssid: Some(b"Demo Network".to_vec()),
                    gateway_mac: Some(DEMO_MAC.to_vec()),
                },
            ]
        );
    }

    #[test]
    fn names_the_core_refuses_are_left_out() {
        let routes = [Route {
            interface: "wlan0".into(),
            gateway: Ipv4Addr::UNSPECIFIED,
            metric: 1,
        }];
        let long = vec![b'x'; MAX_SSID_BYTES + 1];
        for name in [
            wifi("wlan0", b""),
            wifi("wlan0", &long),
            wifi("wlan1", b"Demo"),
        ] {
            assert_eq!(observations(&routes, &[], &[name])[0].ssid, None);
        }
        let longest = vec![b'x'; MAX_SSID_BYTES];
        assert_eq!(
            observations(&routes, &[], &[wifi("wlan0", &longest)])[0].ssid,
            Some(longest)
        );
        assert!(!format!("{:?}", wifi("wlan0", b"Secret Place")).contains("Secret"));
    }

    #[test]
    fn odd_addresses_are_not_hardware_addresses() {
        assert!(is_hardware_address(&DEMO_MAC));
        assert!(!is_hardware_address(&[0; 6]));
        assert!(!is_hardware_address(&[0xFF; 6]));
        assert!(!is_hardware_address(&[1, 2, 3]));
        assert_eq!(
            hardware_address("02:00:5e:10:00:01"),
            Some(DEMO_MAC.to_vec())
        );
        assert_eq!(hardware_address("2:0:5e:10:0:1"), None);
        assert_eq!(hardware_address("zz:00:5e:10:00:01"), None);
    }
}
