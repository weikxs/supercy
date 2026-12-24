//! Telling sync which networks this PC is on (H7, T23): at start and whenever a card or a route
//! changes (`NotifyIpInterfaceChange`, `NotifyRouteChange2`).
//!
//! How a network is identified: Windows 11 24H2 and later hand the Wi-Fi name (SSID) only to apps
//! allowed to use the person's location, and Supercy does not ask for that. So each card's
//! network is known by the card and its default gateway's hardware address: the default routes
//! come from `GetIpForwardTable2`, the gateway's address from the neighbour table
//! (`GetIpNetTable2`) or, when it is not there yet, from `ResolveIpNetEntry2`. The SSID is never
//! reported.
//!
//! Public networks: the category of each connected network comes from `INetworkListManager`
//! (COM). Cards on a "Public" network are left out of the report entirely, so sync never listens
//! or announces there; cards whose category cannot be read are left out too, and when the
//! categories cannot be read at all nothing is reported (T23). A network switched to "Public"
//! in the settings changes no card or route, so the categories are also read every 30 seconds
//! and the networks reported again when they changed.
//!
//! The work runs on a thread of its own (resolving a gateway can wait for the network, and COM
//! needs its own apartment); the change notifications post to the app window, which waits for the
//! changes to settle and then asks that thread to look again.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use cy_ffi::{NetworkObservation, SupercyEngine};
use windows::Win32::Networking::NetworkListManager::{
    INetworkConnection, INetworkListManager, NetworkListManager,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::Foundation::{HANDLE, HWND};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, ConvertInterfaceLuidToGuid, FreeMibTable, GetIpForwardTable2,
    GetIpNetTable2, MIB_IPFORWARD_ROW2, MIB_IPFORWARD_TABLE2, MIB_IPINTERFACE_ROW, MIB_IPNET_ROW2,
    MIB_IPNET_TABLE2, MIB_NOTIFICATION_TYPE, NotifyIpInterfaceChange, NotifyRouteChange2,
    ResolveIpNetEntry2,
};
use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, IN_ADDR, IN_ADDR_0, IN6_ADDR, IN6_ADDR_0, NlnsIncomplete,
    NlnsUnreachable, SOCKADDR_IN, SOCKADDR_IN6, SOCKADDR_IN6_0, SOCKADDR_INET,
};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_sys::core::GUID;

use crate::sync::networks::{
    Category, Connection, Neighbor, Route, connections_changed, guid_name, observations,
};
use crate::win::consts::WM_NETWORK_CHANGED;

/// `NO_ERROR`.
const NO_ERROR: u32 = 0;
/// How often the networks' categories are read between change notifications.
const CATEGORY_POLL: Duration = Duration::from_secs(30);

/// The change notifications and the thread that looks at the networks.
pub struct NetworkWatch {
    signals: Sender<()>,
    notifications: Vec<HANDLE>,
}

impl NetworkWatch {
    /// Starts watching: the networks are reported now, and again after changes, which are posted
    /// to `window` as `WM_NETWORK_CHANGED`.
    pub fn start(window: HWND, engine: Arc<SupercyEngine>) -> Self {
        let (signals, received) = channel();
        // The thread ends when the sender is dropped with the watch; it is not joined, since a
        // gateway being resolved may keep it a moment.
        let spawned = thread::Builder::new()
            .name("networks".into())
            .spawn(move || watch(&engine, &received));
        let notifications = if spawned.is_ok() {
            subscribe(window)
        } else {
            Vec::new()
        };
        let watch = Self {
            signals,
            notifications,
        };
        watch.refresh();
        watch
    }

    /// Looks at the networks again and reports them.
    pub fn refresh(&self) {
        // The thread may have ended; then there is nobody to report to.
        let _ = self.signals.send(());
    }
}

impl Drop for NetworkWatch {
    fn drop(&mut self) {
        for handle in &self.notifications {
            // SAFETY: a handle from `subscribe`, cancelled once; Windows waits for a callback in
            // progress to return.
            unsafe { CancelMibChangeNotify2(*handle) };
        }
    }
}

/// Registers for card and route changes, posted to `window`.
fn subscribe(window: HWND) -> Vec<HANDLE> {
    let context = window.cast_const();
    let mut handles = Vec::new();
    let (mut interfaces, mut routes): (HANDLE, HANDLE) = (null_mut(), null_mut());
    // SAFETY: the callbacks only post a message to `window` (the context); the handles are
    // cancelled when the watch is dropped, before the window goes.
    unsafe {
        if NotifyIpInterfaceChange(
            AF_UNSPEC,
            Some(interface_changed),
            context,
            false,
            &raw mut interfaces,
        ) == NO_ERROR
        {
            handles.push(interfaces);
        }
        if NotifyRouteChange2(
            AF_UNSPEC,
            Some(route_changed),
            context,
            false,
            &raw mut routes,
        ) == NO_ERROR
        {
            handles.push(routes);
        }
    }
    handles
}

unsafe extern "system" fn interface_changed(
    context: *const core::ffi::c_void,
    _row: *const MIB_IPINTERFACE_ROW,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    changed(context);
}

unsafe extern "system" fn route_changed(
    context: *const core::ffi::c_void,
    _row: *const MIB_IPFORWARD_ROW2,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    changed(context);
}

/// Tells the app window that the networks changed (from a system thread).
fn changed(window: *const core::ffi::c_void) {
    // SAFETY: posting a plain message; a window that is gone only makes the call fail.
    unsafe { PostMessageW(window.cast_mut(), WM_NETWORK_CHANGED, 0, 0) };
}

/// The watching thread: reports the networks each time it is asked, until the watch is dropped.
/// In between it reads the categories every [`CATEGORY_POLL`] and reports again when they
/// changed: a network switched to "Public" in the settings changes no card or route, so no
/// notification says so, yet sync must stop listening there at once (T23).
fn watch(engine: &SupercyEngine, signals: &Receiver<()>) {
    // SAFETY: COM for this thread only, ended below.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let mut reported: Option<Vec<Connection>> = None;
    let read = || if com { connections() } else { None };
    loop {
        let now = match signals.recv_timeout(CATEGORY_POLL) {
            Ok(()) => {
                // Several changes at once are looked at once.
                while signals.try_recv().is_ok() {}
                read()
            }
            Err(RecvTimeoutError::Timeout) => {
                let now = read();
                if !connections_changed(reported.as_deref(), now.as_deref()) {
                    continue;
                }
                now
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let seen = now.as_deref().map(observe).unwrap_or_default();
        reported = now;
        // A refused report changes nothing in the core; the next change reports again.
        let _ = engine.set_networks(seen);
    }
    if com {
        // SAFETY: balances the CoInitializeEx above, on the same thread.
        unsafe { CoUninitialize() };
    }
}

/// The observations of this PC's networks now, given its connections (see the module notes).
fn observe(connections: &[Connection]) -> Vec<NetworkObservation> {
    let routes = default_routes();
    let mut neighbors = neighbors();
    for (route, luid) in &routes {
        let allowed = connections.iter().any(|connection| {
            connection.interface == route.interface && connection.category != Category::Public
        });
        let known = neighbors.iter().any(|neighbor| {
            neighbor.usable
                && neighbor.address == route.gateway
                && neighbor.interface == route.interface
        });
        if allowed && !known && !route.gateway.is_unspecified() {
            neighbors.extend(resolve(route, *luid));
        }
    }
    let routes: Vec<Route> = routes.into_iter().map(|(route, _)| route).collect();
    observations(&routes, &neighbors, connections)
}

/// The connected networks' cards and categories; `None` when they cannot be read.
fn connections() -> Option<Vec<Connection>> {
    // SAFETY: COM is initialised on this thread; the interfaces are released when dropped.
    unsafe {
        let manager: INetworkListManager =
            CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL).ok()?;
        let list = manager.GetNetworkConnections().ok()?;
        let mut found = Vec::new();
        loop {
            let mut slot: [Option<INetworkConnection>; 1] = [None];
            if list.Next(&mut slot, None).is_err() {
                break;
            }
            let Some(connection) = slot[0].take() else {
                break;
            };
            let (Ok(adapter), Ok(network)) = (connection.GetAdapterId(), connection.GetNetwork())
            else {
                continue;
            };
            let Ok(category) = network.GetCategory() else {
                continue;
            };
            found.push(Connection {
                interface: guid_name(adapter.data1, adapter.data2, adapter.data3, adapter.data4),
                category: Category::from_value(category.0),
            });
        }
        Some(found)
    }
}

/// The default routes, with each card's LUID (to resolve its gateway).
fn default_routes() -> Vec<(Route, u64)> {
    let mut table: *mut MIB_IPFORWARD_TABLE2 = null_mut();
    // SAFETY: `table` is a valid out pointer; the table is freed below.
    if unsafe { GetIpForwardTable2(AF_UNSPEC, &raw mut table) } != NO_ERROR || table.is_null() {
        return Vec::new();
    }
    // SAFETY: Windows filled `NumEntries` rows after the header; they are read before the free.
    let rows = unsafe {
        let count = (*table).NumEntries as usize;
        std::slice::from_raw_parts(
            (&raw const (*table).Table).cast::<MIB_IPFORWARD_ROW2>(),
            count,
        )
    };
    let routes = rows
        .iter()
        .filter(|row| row.DestinationPrefix.PrefixLength == 0 && !row.Loopback)
        .filter_map(|row| {
            let interface = card_name(&row.InterfaceLuid)?;
            let gateway = address(&row.NextHop)?;
            // SAFETY: every variant of the LUID union is the same 64 bits.
            let luid = unsafe { row.InterfaceLuid.Value };
            Some((
                Route {
                    interface,
                    gateway,
                    metric: row.Metric,
                },
                luid,
            ))
        })
        .collect();
    // SAFETY: the table came from GetIpForwardTable2 and is freed once; `rows` is not used after.
    unsafe { FreeMibTable(table.cast_const().cast()) };
    routes
}

/// The neighbour table: addresses and hardware addresses per card.
fn neighbors() -> Vec<Neighbor> {
    let mut table: *mut MIB_IPNET_TABLE2 = null_mut();
    // SAFETY: `table` is a valid out pointer; the table is freed below.
    if unsafe { GetIpNetTable2(AF_UNSPEC, &raw mut table) } != NO_ERROR || table.is_null() {
        return Vec::new();
    }
    // SAFETY: as in `default_routes`.
    let rows = unsafe {
        let count = (*table).NumEntries as usize;
        std::slice::from_raw_parts((&raw const (*table).Table).cast::<MIB_IPNET_ROW2>(), count)
    };
    let found = rows.iter().filter_map(neighbor).collect();
    // SAFETY: the table came from GetIpNetTable2 and is freed once.
    unsafe { FreeMibTable(table.cast_const().cast()) };
    found
}

fn neighbor(row: &MIB_IPNET_ROW2) -> Option<Neighbor> {
    let length = (row.PhysicalAddressLength as usize).min(row.PhysicalAddress.len());
    Some(Neighbor {
        interface: card_name(&row.InterfaceLuid)?,
        address: address(&row.Address)?,
        mac: row.PhysicalAddress[..length].to_vec(),
        usable: row.State != NlnsUnreachable && row.State != NlnsIncomplete,
    })
}

/// Asks the card for `route`'s gateway's hardware address (it may send an ARP or neighbour
/// request and wait for the answer).
fn resolve(route: &Route, luid: u64) -> Option<Neighbor> {
    let mut row = MIB_IPNET_ROW2 {
        Address: socket_address(route.gateway),
        InterfaceLuid: NET_LUID_LH { Value: luid },
        ..MIB_IPNET_ROW2::default()
    };
    // SAFETY: `row` names the address and card; Windows fills in the rest.
    if unsafe { ResolveIpNetEntry2(&raw mut row, null()) } != NO_ERROR {
        return None;
    }
    neighbor(&row)
}

/// A card's name as the core knows it (its adapter id), from its LUID.
fn card_name(luid: &NET_LUID_LH) -> Option<String> {
    let mut guid = GUID {
        data1: 0,
        data2: 0,
        data3: 0,
        data4: [0; 8],
    };
    // SAFETY: valid pointers for the call.
    let found = unsafe { ConvertInterfaceLuidToGuid(luid, &raw mut guid) } == NO_ERROR;
    found.then(|| guid_name(guid.data1, guid.data2, guid.data3, guid.data4))
}

/// The address in a socket address, for IPv4 and IPv6.
fn address(socket: &SOCKADDR_INET) -> Option<IpAddr> {
    // SAFETY: the family says which variant of the union is filled; all are plain data.
    unsafe {
        match socket.si_family {
            AF_INET => Some(IpAddr::V4(Ipv4Addr::from(
                socket.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes(),
            ))),
            AF_INET6 => Some(IpAddr::V6(Ipv6Addr::from(socket.Ipv6.sin6_addr.u.Byte))),
            _ => None,
        }
    }
}

/// A socket address for `ip`, port 0.
fn socket_address(ip: IpAddr) -> SOCKADDR_INET {
    match ip {
        IpAddr::V4(v4) => SOCKADDR_INET {
            Ipv4: SOCKADDR_IN {
                sin_family: AF_INET,
                sin_port: 0,
                sin_addr: IN_ADDR {
                    S_un: IN_ADDR_0 {
                        S_addr: u32::from_ne_bytes(v4.octets()),
                    },
                },
                sin_zero: [0; 8],
            },
        },
        IpAddr::V6(v6) => SOCKADDR_INET {
            Ipv6: SOCKADDR_IN6 {
                sin6_family: AF_INET6,
                sin6_port: 0,
                sin6_flowinfo: 0,
                sin6_addr: IN6_ADDR {
                    u: IN6_ADDR_0 { Byte: v6.octets() },
                },
                Anonymous: SOCKADDR_IN6_0 { sin6_scope_id: 0 },
            },
        },
    }
}
