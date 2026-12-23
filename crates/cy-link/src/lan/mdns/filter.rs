//! Which received mDNS packets are looked at (RFC 6762 section 11).
//!
//! A packet counts only when it was sent from port 5353 to the mDNS group, arrived on one of the cards in use,
//! came from an address on that card's link and, where the system reports it, still has the IP TTL or hop
//! limit of 255 it must be sent with, so no router forwarded it. Everything else is dropped unread. The checks
//! are pure.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::lan::interfaces::{Eligible, peer_is_on_link};

/// The mDNS port.
pub const PORT: u16 = 5353;
/// The IPv4 mDNS group.
pub const GROUP_V4: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
/// The IPv6 mDNS group.
pub const GROUP_V6: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0xfb);
/// The TTL and hop limit every packet is sent with and must arrive with.
pub const LINK_TTL: u8 = 255;

/// How a packet arrived, as the system reported it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrival {
    /// Where it came from.
    pub src: SocketAddr,
    /// The destination address in its IP header.
    pub dst: Option<IpAddr>,
    /// The card it arrived on.
    pub if_index: Option<u32>,
    /// Its IP TTL or hop limit.
    pub ttl: Option<u8>,
}

/// The index of the card in use that `arrival` came in on, when the packet may be read. With `ttl_required`
/// (the system reports the TTL) a packet without one is dropped too.
#[must_use]
pub fn admit(arrival: &Arrival, cards: &[Eligible], ttl_required: bool) -> Option<u32> {
    if arrival.src.port() != PORT || !to_group(arrival.dst) {
        return None;
    }
    match arrival.ttl {
        Some(LINK_TTL) => {}
        None if !ttl_required => {}
        _ => return None,
    }
    let index = arrival.if_index?;
    let peer = arrival.src.ip();
    cards
        .iter()
        .filter(|card| card.index == index && card.addr.is_ipv4() == peer.is_ipv4())
        .any(|card| peer_is_on_link(card, peer, Some(index)))
        .then_some(index)
}

fn to_group(dst: Option<IpAddr>) -> bool {
    match dst {
        Some(IpAddr::V4(v4)) => v4 == GROUP_V4,
        Some(IpAddr::V6(v6)) => v6 == GROUP_V6,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv6Addr, SocketAddr, SocketAddrV6};

    use super::{Arrival, GROUP_V4, GROUP_V6, PORT, admit};
    use crate::lan::interfaces::Eligible;

    fn cards() -> Vec<Eligible> {
        vec![
            Eligible {
                interface: "en0".to_owned(),
                index: 4,
                addr: IpAddr::from([192, 168, 1, 10]),
                prefix: 24,
            },
            Eligible {
                interface: "en0".to_owned(),
                index: 4,
                addr: IpAddr::from(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0x10)),
                prefix: 64,
            },
            Eligible {
                interface: "en1".to_owned(),
                index: 7,
                addr: IpAddr::from([10, 0, 0, 2]),
                prefix: 8,
            },
        ]
    }

    fn v4(from: [u8; 4], port: u16) -> Arrival {
        Arrival {
            src: SocketAddr::from((from, port)),
            dst: Some(IpAddr::V4(GROUP_V4)),
            if_index: Some(4),
            ttl: Some(255),
        }
    }

    #[test]
    fn a_packet_from_the_link_to_the_group_is_read_on_its_card() {
        assert_eq!(admit(&v4([192, 168, 1, 77], PORT), &cards(), true), Some(4));
        let v6 = Arrival {
            src: SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0x99),
                PORT,
                0,
                4,
            )),
            dst: Some(IpAddr::V6(GROUP_V6)),
            if_index: Some(4),
            ttl: Some(255),
        };
        assert_eq!(admit(&v6, &cards(), true), Some(4));
    }

    #[test]
    fn a_packet_from_off_the_link_is_dropped() {
        // Another subnet, a public address, and the subnet of another card than the one it arrived on.
        for from in [[192, 168, 2, 77], [8, 8, 8, 8], [10, 0, 0, 9]] {
            assert_eq!(admit(&v4(from, PORT), &cards(), true), None, "{from:?}");
        }
        let unknown_card = Arrival {
            if_index: Some(9),
            ..v4([192, 168, 1, 77], PORT)
        };
        assert_eq!(admit(&unknown_card, &cards(), true), None);
        let no_card = Arrival {
            if_index: None,
            ..v4([192, 168, 1, 77], PORT)
        };
        assert_eq!(admit(&no_card, &cards(), true), None);
    }

    #[test]
    fn a_routed_packet_is_dropped_by_its_ttl() {
        for ttl in [Some(254), Some(1), Some(64)] {
            let routed = Arrival {
                ttl,
                ..v4([192, 168, 1, 77], PORT)
            };
            assert_eq!(admit(&routed, &cards(), true), None, "{ttl:?}");
            assert_eq!(admit(&routed, &cards(), false), None, "{ttl:?}");
        }
        let unknown = Arrival {
            ttl: None,
            ..v4([192, 168, 1, 77], PORT)
        };
        assert_eq!(admit(&unknown, &cards(), true), None);
        assert_eq!(admit(&unknown, &cards(), false), Some(4));
    }

    #[test]
    fn legacy_and_unicast_packets_are_dropped() {
        assert_eq!(admit(&v4([192, 168, 1, 77], 40_000), &cards(), true), None);
        let unicast = Arrival {
            dst: Some(IpAddr::from([192, 168, 1, 10])),
            ..v4([192, 168, 1, 77], PORT)
        };
        assert_eq!(admit(&unicast, &cards(), true), None);
        let unknown = Arrival {
            dst: None,
            ..v4([192, 168, 1, 77], PORT)
        };
        assert_eq!(admit(&unknown, &cards(), true), None);
    }
}
