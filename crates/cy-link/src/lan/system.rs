//! The desktop systems' network cards, through `netdev`. Other platforms describe their cards through their
//! own shell.

use std::net::IpAddr;

use netdev::interface::types::InterfaceType;

use super::interfaces::{Interface, InterfaceKind};

/// The cards this system reports.
#[must_use]
pub fn system_interfaces() -> Vec<Interface> {
    netdev::get_interfaces().iter().map(describe).collect()
}

fn describe(card: &netdev::Interface) -> Interface {
    let v4 = card
        .ipv4
        .iter()
        .map(|net| (IpAddr::V4(net.addr()), net.prefix_len()));
    let v6 = card
        .ipv6
        .iter()
        .map(|net| (IpAddr::V6(net.addr()), net.prefix_len()));
    Interface {
        name: card.name.clone(),
        friendly_name: card.friendly_name.clone(),
        description: card.description.clone(),
        index: card.index,
        kind: kind(card.if_type),
        is_up: card.is_up(),
        is_loopback: card.is_loopback(),
        is_point_to_point: card.is_point_to_point(),
        supports_multicast: card.is_multicast(),
        is_virtual: is_virtual(&card.name),
        addrs: v4.chain(v6).collect(),
    }
}

/// Linux: a card with no device behind it in sysfs (bridges, veth pairs, tunnels, dummy cards) is virtual.
#[cfg(target_os = "linux")]
fn is_virtual(name: &str) -> bool {
    if name.is_empty() || name.contains('/') || name.starts_with('.') {
        return true;
    }
    let device = std::path::Path::new("/sys/class/net")
        .join(name)
        .join("device");
    match device.canonicalize() {
        Ok(real) => real.starts_with("/sys/devices/virtual"),
        Err(_) => true,
    }
}

/// Other systems give no such word; their names, display names and descriptions are checked instead.
#[cfg(not(target_os = "linux"))]
fn is_virtual(_: &str) -> bool {
    false
}

fn kind(if_type: InterfaceType) -> InterfaceKind {
    match if_type {
        InterfaceType::Ethernet
        | InterfaceType::Ethernet3Megabit
        | InterfaceType::FastEthernetT
        | InterfaceType::FastEthernetFx
        | InterfaceType::GigabitEthernet => InterfaceKind::Ethernet,
        InterfaceType::Wireless80211 => InterfaceKind::Wireless,
        _ => InterfaceKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::system_interfaces;
    use crate::lan::interfaces::eligible;

    #[test]
    fn this_machine_never_offers_loopback_or_public_addresses() {
        for found in eligible(&system_interfaces()) {
            assert!(
                !found.addr.is_loopback() && !found.addr.is_unspecified(),
                "{found:?}"
            );
            assert!(crate::lan::interfaces::is_private(found.addr));
        }
    }
}
