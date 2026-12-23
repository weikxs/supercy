//! Reading the control messages `recvmsg` returns with a packet: the card it arrived on, its destination and
//! its TTL or hop limit. Pure: the platform's header layout and message numbers are passed in, so every
//! layout is tested on any system.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// How a platform lays out `struct cmsghdr` and numbers the messages read here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// Bytes of `cmsg_len` (`size_t` on Linux, `socklen_t` on macOS).
    pub len_size: usize,
    /// What headers and data are aligned to.
    pub align: usize,
    /// `IPPROTO_IP`.
    pub level_ip: i32,
    /// `IPPROTO_IPV6`.
    pub level_ipv6: i32,
    /// `IP_PKTINFO`.
    pub ip_pktinfo: i32,
    /// The type of the IPv4 TTL message (`IP_TTL` on Linux, `IP_RECVTTL` on macOS).
    pub ip_ttl: i32,
    /// `IPV6_PKTINFO`.
    pub ipv6_pktinfo: i32,
    /// `IPV6_HOPLIMIT`.
    pub ipv6_hoplimit: i32,
}

/// What the control messages said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Ancillary {
    /// The card the packet arrived on.
    pub if_index: Option<u32>,
    /// The destination address in its IP header.
    pub dst: Option<IpAddr>,
    /// Its TTL or hop limit.
    pub ttl: Option<u8>,
}

const INT: usize = 4;
const V4_PKTINFO: usize = 12;
const V6_PKTINFO: usize = 20;

/// Reads `control`; messages that are malformed or of other kinds are ignored, and reading stops at the first
/// header that does not fit.
#[must_use]
pub fn parse(control: &[u8], layout: &Layout) -> Ancillary {
    let header = layout.len_size + 2 * INT;
    let data_at = align(header, layout.align);
    let mut found = Ancillary::default();
    let mut at = 0;
    while let Some(head) = control.get(at..at + header) {
        let Some(len) = read_len(&head[..layout.len_size]) else {
            break;
        };
        let (Some(level), Some(kind)) = (
            read_i32(&head[layout.len_size..]),
            read_i32(&head[layout.len_size + INT..]),
        ) else {
            break;
        };
        if len < data_at {
            break;
        }
        let Some(data) = control.get(at + data_at..at + len) else {
            break;
        };
        read_message(&mut found, layout, level, kind, data);
        let step = align(len, layout.align);
        at = match at.checked_add(step) {
            Some(next) => next,
            None => break,
        };
    }
    found
}

fn read_message(found: &mut Ancillary, layout: &Layout, level: i32, kind: i32, data: &[u8]) {
    if level == layout.level_ip && kind == layout.ip_pktinfo && data.len() >= V4_PKTINFO {
        found.if_index = read_u32(data);
        let addr: Option<[u8; 4]> = data.get(8..12).and_then(|b| b.try_into().ok());
        found.dst = addr.map(|b| IpAddr::V4(Ipv4Addr::from(b)));
    } else if level == layout.level_ip && kind == layout.ip_ttl {
        found.ttl = read_ttl(data);
    } else if level == layout.level_ipv6 && kind == layout.ipv6_pktinfo && data.len() >= V6_PKTINFO
    {
        let addr: Option<[u8; 16]> = data.get(..16).and_then(|b| b.try_into().ok());
        found.dst = addr.map(|b| IpAddr::V6(Ipv6Addr::from(b)));
        found.if_index = data.get(16..).and_then(read_u32);
    } else if level == layout.level_ipv6 && kind == layout.ipv6_hoplimit {
        found.ttl = read_ttl(data);
    }
}

/// An `int` TTL (Linux, and hop limits everywhere) or a single byte (macOS's `IP_RECVTTL`).
fn read_ttl(data: &[u8]) -> Option<u8> {
    match data.len() {
        0 => None,
        1..INT => data.first().copied(),
        _ => read_i32(data).and_then(|ttl| u8::try_from(ttl).ok()),
    }
}

fn read_len(bytes: &[u8]) -> Option<usize> {
    match bytes.len() {
        4 => read_u32(bytes).and_then(|n| usize::try_from(n).ok()),
        8 => {
            let raw: [u8; 8] = bytes.try_into().ok()?;
            usize::try_from(u64::from_ne_bytes(raw)).ok()
        }
        _ => None,
    }
}

fn read_u32(bytes: &[u8]) -> Option<u32> {
    let raw: [u8; 4] = bytes.get(..INT)?.try_into().ok()?;
    Some(u32::from_ne_bytes(raw))
}

fn read_i32(bytes: &[u8]) -> Option<i32> {
    let raw: [u8; 4] = bytes.get(..INT)?.try_into().ok()?;
    Some(i32::from_ne_bytes(raw))
}

fn align(len: usize, to: usize) -> usize {
    if to <= 1 {
        return len;
    }
    len.div_ceil(to).saturating_mul(to)
}

/// This system's layout.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[must_use]
pub fn ours() -> Layout {
    Layout {
        len_size: std::mem::size_of::<libc::cmsghdr>() - 2 * INT,
        #[cfg(target_os = "linux")]
        align: std::mem::size_of::<usize>(),
        #[cfg(target_os = "macos")]
        align: INT,
        level_ip: libc::IPPROTO_IP,
        level_ipv6: libc::IPPROTO_IPV6,
        ip_pktinfo: libc::IP_PKTINFO,
        #[cfg(target_os = "linux")]
        ip_ttl: libc::IP_TTL,
        #[cfg(target_os = "macos")]
        ip_ttl: libc::IP_RECVTTL,
        ipv6_pktinfo: libc::IPV6_PKTINFO,
        ipv6_hoplimit: libc::IPV6_HOPLIMIT,
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use proptest::prelude::*;

    use super::{Ancillary, Layout, parse};

    const LINUX: Layout = Layout {
        len_size: 8,
        align: 8,
        level_ip: 0,
        level_ipv6: 41,
        ip_pktinfo: 8,
        ip_ttl: 2,
        ipv6_pktinfo: 50,
        ipv6_hoplimit: 52,
    };

    const MACOS: Layout = Layout {
        len_size: 4,
        align: 4,
        level_ip: 0,
        level_ipv6: 41,
        ip_pktinfo: 26,
        ip_ttl: 24,
        ipv6_pktinfo: 46,
        ipv6_hoplimit: 47,
    };

    /// One control message in `layout`, padded to the next header.
    fn message(layout: &Layout, level: i32, kind: i32, data: &[u8]) -> Vec<u8> {
        let header = layout.len_size + 8;
        let data_at = header.div_ceil(layout.align) * layout.align;
        let len = data_at + data.len();
        let mut out = Vec::new();
        if layout.len_size == 8 {
            out.extend_from_slice(&u64::try_from(len).unwrap().to_ne_bytes());
        } else {
            out.extend_from_slice(&u32::try_from(len).unwrap().to_ne_bytes());
        }
        out.extend_from_slice(&level.to_ne_bytes());
        out.extend_from_slice(&kind.to_ne_bytes());
        out.resize(data_at, 0);
        out.extend_from_slice(data);
        out.resize(len.div_ceil(layout.align) * layout.align, 0);
        out
    }

    fn v4_pktinfo(index: u32, dst: [u8; 4]) -> Vec<u8> {
        let mut data = index.to_ne_bytes().to_vec();
        data.extend_from_slice(&[192, 168, 1, 10]);
        data.extend_from_slice(&dst);
        data
    }

    #[test]
    fn linux_ipv4_messages_are_read() {
        let mut control = message(&LINUX, 0, 8, &v4_pktinfo(3, [224, 0, 0, 251]));
        control.extend(message(&LINUX, 0, 2, &255i32.to_ne_bytes()));

        assert_eq!(
            parse(&control, &LINUX),
            Ancillary {
                if_index: Some(3),
                dst: Some(IpAddr::V4(Ipv4Addr::new(224, 0, 0, 251))),
                ttl: Some(255),
            }
        );
    }

    #[test]
    fn macos_ipv4_messages_with_a_one_byte_ttl_are_read() {
        let mut control = message(&MACOS, 0, 24, &[64]);
        control.extend(message(&MACOS, 0, 26, &v4_pktinfo(5, [224, 0, 0, 251])));

        let found = parse(&control, &MACOS);

        assert_eq!(found.ttl, Some(64));
        assert_eq!(found.if_index, Some(5));
    }

    #[test]
    fn ipv6_messages_are_read_in_both_layouts() {
        let group = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0xfb);
        let mut pktinfo = group.octets().to_vec();
        pktinfo.extend_from_slice(&9u32.to_ne_bytes());
        for layout in [LINUX, MACOS] {
            let mut control = message(&layout, 41, layout.ipv6_hoplimit, &255i32.to_ne_bytes());
            control.extend(message(&layout, 41, layout.ipv6_pktinfo, &pktinfo));

            assert_eq!(
                parse(&control, &layout),
                Ancillary {
                    if_index: Some(9),
                    dst: Some(IpAddr::V6(group)),
                    ttl: Some(255),
                }
            );
        }
    }

    #[test]
    fn malformed_and_foreign_messages_are_ignored() {
        // A short pktinfo, another level, a length past the end, and a length shorter than a header.
        let short = message(&LINUX, 0, 8, &[1, 2, 3]);
        assert_eq!(parse(&short, &LINUX), Ancillary::default());
        let other = message(&LINUX, 1, 2, &255i32.to_ne_bytes());
        assert_eq!(parse(&other, &LINUX), Ancillary::default());
        let mut past_end = message(&LINUX, 0, 2, &255i32.to_ne_bytes());
        past_end[0] = 200;
        assert_eq!(parse(&past_end, &LINUX), Ancillary::default());
        let mut tiny = message(&LINUX, 0, 2, &255i32.to_ne_bytes());
        tiny[..8].copy_from_slice(&4u64.to_ne_bytes());
        assert_eq!(parse(&tiny, &LINUX), Ancillary::default());
        assert_eq!(parse(&[], &LINUX), Ancillary::default());
        // A TTL out of range is no TTL.
        let wild = message(&LINUX, 0, 2, &300i32.to_ne_bytes());
        assert_eq!(parse(&wild, &LINUX).ttl, None);
    }

    proptest! {
        #[test]
        fn any_control_bytes_are_read_without_panicking(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
            let _ = parse(&bytes, &LINUX);
            let _ = parse(&bytes, &MACOS);
        }
    }
}
