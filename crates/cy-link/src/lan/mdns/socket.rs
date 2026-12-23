//! The mDNS socket of one IP version: bound to port 5353, in the group on each card in use, sending only to
//! the group with TTL 255, and reporting for each packet the card, destination, source and (on Linux and
//! macOS) TTL it arrived with.
//!
//! Windows reports the card and destination but not the TTL; there the on-link source and group destination
//! checks of [`super::filter`] stand alone. Nothing is ever sent to a unicast address.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use socket2::{Domain, SockAddr};

use super::filter::{Arrival, GROUP_V4, GROUP_V6, LINK_TTL, PORT};
use super::wire::MAX_PACKET;
use crate::lan::interfaces::Eligible;

/// Whether this system reports each packet's TTL, so a packet without one is dropped.
pub const TTL_REPORTED: bool = cfg!(any(target_os = "linux", target_os = "macos"));
/// How long one receive waits, so a stopped receiver notices soon.
pub const RECV_WAIT: Duration = Duration::from_millis(200);

/// The group of `v6`'s IP version, on the mDNS port.
#[must_use]
pub fn group(v6: bool) -> SocketAddr {
    if v6 {
        SocketAddr::from((GROUP_V6, PORT))
    } else {
        SocketAddr::from((GROUP_V4, PORT))
    }
}

/// One IP version's socket.
pub struct McastSocket {
    inner: sys::Inner,
    v6: bool,
}

impl McastSocket {
    /// Opens the socket of one IP version and joins the group on each of `cards` of that version.
    ///
    /// # Errors
    ///
    /// Fails when the socket cannot be made or bound, or no card could join the group.
    pub fn open(v6: bool, cards: &[Eligible]) -> io::Result<Self> {
        let domain = if v6 { Domain::IPV6 } else { Domain::IPV4 };
        let inner = sys::Inner::new(domain)?;
        let bind: SocketAddr = if v6 {
            SocketAddr::from((Ipv6Addr::UNSPECIFIED, PORT))
        } else {
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT))
        };
        inner.bind(&SockAddr::from(bind))?;
        let mut joined = 0;
        let mut seen: Vec<u32> = Vec::new();
        for card in cards.iter().filter(|c| c.addr.is_ipv6() == v6) {
            if seen.contains(&card.index) {
                continue;
            }
            seen.push(card.index);
            let result = match card.addr {
                IpAddr::V4(addr) => inner.join_v4(&GROUP_V4, &addr),
                IpAddr::V6(_) => inner.join_v6(&GROUP_V6, card.index),
            };
            match result {
                Ok(()) => joined += 1,
                // The card already holds the membership through another address.
                Err(error) if error.kind() == io::ErrorKind::AddrInUse => joined += 1,
                Err(error) => {
                    tracing::debug!(%error, card = %card.interface, "could not join mDNS")
                }
            }
        }
        if joined == 0 {
            return Err(io::Error::new(
                io::ErrorKind::AddrNotAvailable,
                "no card joined the mDNS group",
            ));
        }
        inner.set_ttl(v6, u32::from(LINK_TTL))?;
        Ok(Self { inner, v6 })
    }

    /// Whether this is the IPv6 socket.
    #[must_use]
    pub fn is_v6(&self) -> bool {
        self.v6
    }

    /// Sends `packet` to the group out of `card`.
    ///
    /// # Errors
    ///
    /// Fails when the card cannot be chosen or the packet cannot be sent.
    pub fn send(&self, card: &Eligible, packet: &[u8]) -> io::Result<()> {
        match card.addr {
            IpAddr::V4(addr) if !self.v6 => self.inner.set_if_v4(&addr)?,
            IpAddr::V6(_) if self.v6 => self.inner.set_if_v6(card.index)?,
            _ => return Err(io::Error::from(io::ErrorKind::InvalidInput)),
        }
        self.inner
            .send_to(packet, &SockAddr::from(group(self.v6)))
            .map(|_| ())
    }

    /// The next packet and how it arrived; `None` when none came within [`RECV_WAIT`] or it did not fit.
    ///
    /// # Errors
    ///
    /// Fails on a socket error other than a timeout.
    pub fn recv(&self, buffers: &mut Buffers) -> io::Result<Option<(Vec<u8>, Arrival)>> {
        self.inner.recv(self.v6, buffers)
    }
}

fn is_quiet(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

pub use sys::Buffers;

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod sys {
    use std::io;
    use std::mem::MaybeUninit;
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

    use socket2::{Domain, MaybeUninitSlice, MsgHdrMut, Protocol, SockAddr, Socket, Type};

    use super::{MAX_PACKET, RECV_WAIT, is_quiet};
    use crate::lan::mdns::cmsg;
    use crate::lan::mdns::filter::Arrival;

    const CONTROL_LEN: usize = 256;

    /// Receive buffers, made fully initialised once and reused.
    pub struct Buffers {
        data: Vec<MaybeUninit<u8>>,
        control: Vec<MaybeUninit<u8>>,
    }

    impl Default for Buffers {
        fn default() -> Self {
            Self {
                data: vec![MaybeUninit::new(0); MAX_PACKET],
                control: vec![MaybeUninit::new(0); CONTROL_LEN],
            }
        }
    }

    pub struct Inner(Socket);

    impl Inner {
        pub fn new(domain: Domain) -> io::Result<Self> {
            let socket = Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))?;
            socket.set_reuse_address(true)?;
            socket.set_reuse_port(true)?;
            if domain == Domain::IPV6 {
                socket.set_only_v6(true)?;
                raw::enable(&socket, libc::IPPROTO_IPV6, libc::IPV6_RECVPKTINFO)?;
                raw::enable(&socket, libc::IPPROTO_IPV6, libc::IPV6_RECVHOPLIMIT)?;
            } else {
                raw::enable(&socket, libc::IPPROTO_IP, libc::IP_PKTINFO)?;
                raw::enable(&socket, libc::IPPROTO_IP, libc::IP_RECVTTL)?;
            }
            socket.set_read_timeout(Some(RECV_WAIT))?;
            Ok(Self(socket))
        }

        pub fn bind(&self, addr: &SockAddr) -> io::Result<()> {
            self.0.bind(addr)
        }

        pub fn join_v4(&self, group: &Ipv4Addr, card: &Ipv4Addr) -> io::Result<()> {
            self.0.join_multicast_v4(group, card)
        }

        pub fn join_v6(&self, group: &Ipv6Addr, index: u32) -> io::Result<()> {
            self.0.join_multicast_v6(group, index)
        }

        pub fn set_ttl(&self, v6: bool, ttl: u32) -> io::Result<()> {
            if v6 {
                self.0.set_multicast_hops_v6(ttl)
            } else {
                self.0.set_multicast_ttl_v4(ttl)
            }
        }

        pub fn set_if_v4(&self, card: &Ipv4Addr) -> io::Result<()> {
            self.0.set_multicast_if_v4(card)
        }

        pub fn set_if_v6(&self, index: u32) -> io::Result<()> {
            self.0.set_multicast_if_v6(index)
        }

        pub fn send_to(&self, packet: &[u8], to: &SockAddr) -> io::Result<usize> {
            self.0.send_to(packet, to)
        }

        pub fn recv(
            &self,
            v6: bool,
            buffers: &mut Buffers,
        ) -> io::Result<Option<(Vec<u8>, Arrival)>> {
            let empty: SocketAddr = if v6 {
                SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0))
            } else {
                SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))
            };
            let mut from = SockAddr::from(empty);
            let received = {
                let mut parts = [MaybeUninitSlice::new(&mut buffers.data)];
                let mut message = MsgHdrMut::new()
                    .with_addr(&mut from)
                    .with_buffers(&mut parts)
                    .with_control(&mut buffers.control);
                match self.0.recvmsg(&mut message, 0) {
                    Ok(len) => (len, message.control_len(), message.flags().is_truncated()),
                    Err(error) if is_quiet(&error) => return Ok(None),
                    Err(error) => return Err(error),
                }
            };
            let (len, control_len, is_truncated) = received;
            let Some(src) = from.as_socket() else {
                return Ok(None);
            };
            if is_truncated || len > MAX_PACKET {
                return Ok(None);
            }
            let data = raw::initialised(&buffers.data)[..len].to_vec();
            let control = &raw::initialised(&buffers.control)[..control_len.min(CONTROL_LEN)];
            let found = cmsg::parse(control, &cmsg::ours());
            Ok(Some((
                data,
                Arrival {
                    src,
                    dst: found.dst,
                    if_index: found.if_index,
                    ttl: found.ttl,
                },
            )))
        }
    }

    /// The two calls the safe socket API lacks.
    #[allow(unsafe_code)]
    mod raw {
        use std::io;
        use std::mem::MaybeUninit;
        use std::os::fd::AsRawFd;

        use socket2::Socket;

        /// Sets an `int` socket option to 1.
        pub fn enable(socket: &Socket, level: libc::c_int, name: libc::c_int) -> io::Result<()> {
            let one: libc::c_int = 1;
            let len = libc::socklen_t::try_from(std::mem::size_of::<libc::c_int>())
                .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
            // SAFETY: the descriptor is open for the call (`socket` is borrowed), and the value points to a
            // live `c_int` of the length given.
            let result = unsafe {
                libc::setsockopt(
                    socket.as_raw_fd(),
                    level,
                    name,
                    (&raw const one).cast::<libc::c_void>(),
                    len,
                )
            };
            if result == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        }

        /// The bytes of a buffer every element of which is initialised.
        pub fn initialised(buffer: &[MaybeUninit<u8>]) -> &[u8] {
            // SAFETY: `Buffers` makes every element with `MaybeUninit::new` and the system only ever writes
            // bytes into them, so all are initialised; `MaybeUninit<u8>` has the layout of `u8`.
            unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), buffer.len()) }
        }
    }
}

#[cfg(windows)]
mod sys {
    use std::io;
    use std::net::{Ipv4Addr, Ipv6Addr};

    use socket_pktinfo::PktInfoUdpSocket;
    use socket2::{Domain, SockAddr};

    use super::{MAX_PACKET, RECV_WAIT, is_quiet};
    use crate::lan::mdns::filter::Arrival;

    /// How long to wait before looking again when nothing arrived.
    const POLL: std::time::Duration = std::time::Duration::from_millis(25);

    /// The receive buffer.
    pub struct Buffers {
        data: Vec<u8>,
    }

    impl Default for Buffers {
        fn default() -> Self {
            Self {
                data: vec![0; MAX_PACKET],
            }
        }
    }

    pub struct Inner(PktInfoUdpSocket);

    impl Inner {
        pub fn new(domain: Domain) -> io::Result<Self> {
            let socket = PktInfoUdpSocket::new(domain)?;
            socket.set_reuse_address(true)?;
            socket.set_nonblocking(true)?;
            Ok(Self(socket))
        }

        pub fn bind(&self, addr: &SockAddr) -> io::Result<()> {
            self.0.bind(addr)
        }

        pub fn join_v4(&self, group: &Ipv4Addr, card: &Ipv4Addr) -> io::Result<()> {
            self.0.join_multicast_v4(group, card)
        }

        pub fn join_v6(&self, group: &Ipv6Addr, index: u32) -> io::Result<()> {
            self.0.join_multicast_v6(group, index)
        }

        pub fn set_ttl(&self, v6: bool, ttl: u32) -> io::Result<()> {
            if v6 {
                self.0.set_multicast_hops_v6(ttl)
            } else {
                self.0.set_multicast_ttl_v4(ttl)
            }
        }

        pub fn set_if_v4(&self, card: &Ipv4Addr) -> io::Result<()> {
            self.0.set_multicast_if_v4(card)
        }

        pub fn set_if_v6(&self, index: u32) -> io::Result<()> {
            self.0.set_multicast_if_v6(index)
        }

        pub fn send_to(&self, packet: &[u8], to: &SockAddr) -> io::Result<usize> {
            self.0.send_to(packet, to)
        }

        /// Polls the non-blocking socket for up to [`RECV_WAIT`].
        pub fn recv(
            &self,
            _v6: bool,
            buffers: &mut Buffers,
        ) -> io::Result<Option<(Vec<u8>, Arrival)>> {
            let started = std::time::Instant::now();
            loop {
                match self.0.recv(&mut buffers.data) {
                    Ok((len, info)) => {
                        let Some(data) = buffers.data.get(..len) else {
                            return Ok(None);
                        };
                        return Ok(Some((
                            data.to_vec(),
                            Arrival {
                                src: info.addr_src,
                                dst: Some(info.addr_dst),
                                if_index: u32::try_from(info.if_index).ok(),
                                ttl: None,
                            },
                        )));
                    }
                    // A datagram larger than the buffer is dropped.
                    Err(error) if error.raw_os_error() == Some(WSAEMSGSIZE) => return Ok(None),
                    Err(error) if is_quiet(&error) => {
                        if started.elapsed() >= RECV_WAIT {
                            return Ok(None);
                        }
                        std::thread::sleep(POLL);
                    }
                    Err(error) => return Err(error),
                }
            }
        }
    }

    const WSAEMSGSIZE: i32 = 10040;
}
