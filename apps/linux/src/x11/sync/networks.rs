//! Telling sync which networks this computer is on (H7, T23): at start, whenever the network
//! changes, and every half minute in case a change went unnoticed.
//!
//! How a network is identified (see `crate::sync::networks`): each card with a default route,
//! its default gateway's hardware address from the kernel's ARP table, and the Wi-Fi name from
//! `NetworkManager` when it runs (on the system bus, read-only property reads). Without
//! `NetworkManager` the gateway alone identifies the network, as on macOS and Windows.
//!
//! Changes are noticed through GIO's network monitor (netlink on Linux), on the main thread; the
//! looking runs on a thread of its own, since the D-Bus calls and the core's answer may wait. A
//! report is sent only when the observations changed since the last one.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use cy_ffi::{NetworkObservation, SupercyEngine};
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;

use super::super::{hooks, log};
use crate::sync::networks::{WifiName, default_routes, neighbors, observations};

/// The kernel's IPv4 route table.
const ROUTES: &str = "/proc/net/route";
/// The kernel's ARP table.
const ARP: &str = "/proc/net/arp";
/// How often the networks are looked at without a change notification.
const POLL: Duration = Duration::from_secs(30);
/// How long a burst of change notifications may last before the networks are looked at.
const SETTLE: Duration = Duration::from_millis(1_500);
/// The longest wait for one `NetworkManager` answer, in milliseconds.
const DBUS_TIMEOUT_MS: i32 = 1_000;

const NM_NAME: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const NM_DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const NM_WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const NM_ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// `NM_DEVICE_TYPE_WIFI`.
const NM_TYPE_WIFI: u32 = 2;

/// The change notifications and the thread that looks at the networks; both stop when dropped.
pub(crate) struct NetworkWatch {
    signals: Sender<()>,
    monitor: gio::NetworkMonitor,
    handler: Option<glib::SignalHandlerId>,
}

impl NetworkWatch {
    /// Starts watching: the networks are reported now, and again after changes.
    pub(crate) fn start(engine: Arc<SupercyEngine>) -> Self {
        let (signals, received) = channel();
        // The thread ends when the sender is dropped with the watch; it is not joined, since a
        // D-Bus call may keep it a moment.
        if let Err(error) = thread::Builder::new()
            .name("supercy-networks".into())
            .spawn(move || watch(&engine, &received))
        {
            log(&format!("the networks are not watched: {error}"));
        }
        let monitor = gio::NetworkMonitor::default();
        let settling = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let sender = signals.clone();
        let handler = monitor.connect_network_changed(move |_, _| {
            if settling.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            let settling = Arc::clone(&settling);
            let sender = sender.clone();
            glib::timeout_add_local_once(SETTLE, move || {
                settling.store(false, std::sync::atomic::Ordering::SeqCst);
                let _ = sender.send(());
            });
        });
        let watch = Self {
            signals,
            monitor,
            handler: Some(handler),
        };
        watch.refresh();
        watch
    }

    /// Looks at the networks again (they are reported when they changed).
    pub(crate) fn refresh(&self) {
        // The thread may have ended; then there is nobody to report to.
        let _ = self.signals.send(());
    }
}

impl Drop for NetworkWatch {
    fn drop(&mut self) {
        if let Some(handler) = self.handler.take() {
            self.monitor.disconnect(handler);
        }
    }
}

/// The watching thread: looks each time it is asked and every [`POLL`], and reports what
/// changed, until the watch is dropped.
fn watch(engine: &SupercyEngine, signals: &Receiver<()>) {
    let mut reported: Option<Vec<NetworkObservation>> = None;
    loop {
        match signals.recv_timeout(POLL) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // Several requests at once are looked at once.
        while signals.try_recv().is_ok() {}
        let seen = observe();
        if reported.as_ref() == Some(&seen) {
            continue;
        }
        let identified = seen
            .iter()
            .filter(|network| network.ssid.is_some() || network.gateway_mac.is_some())
            .count();
        match engine.set_networks(seen.clone()) {
            Ok(_) => {
                hooks::note(&format!("networks {} {identified}", seen.len()));
                reported = Some(seen);
            }
            // A refused report changes nothing in the core; the next look reports again.
            Err(error) => log(&format!("the networks were not reported: {error}")),
        }
    }
}

/// The observations of this computer's networks now.
fn observe() -> Vec<NetworkObservation> {
    let routes = std::fs::read_to_string(ROUTES).unwrap_or_default();
    let arp = std::fs::read_to_string(ARP).unwrap_or_default();
    let routes = default_routes(&routes);
    if routes.is_empty() {
        return Vec::new();
    }
    observations(&routes, &neighbors(&arp), &wifi_names())
}

/// The Wi-Fi network of each wireless card, as `NetworkManager` reports it; nothing without it.
fn wifi_names() -> Vec<WifiName> {
    let Ok(bus) = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE) else {
        return Vec::new();
    };
    let Some(reply) = call(&bus, NM_PATH, NM_NAME, "GetDevices", None) else {
        return Vec::new();
    };
    let Some(devices) = reply.try_child_value(0) else {
        return Vec::new();
    };
    devices
        .iter()
        .filter_map(|device| device.str().map(str::to_owned))
        .filter_map(|device| wifi_name(&bus, &device))
        .collect()
}

/// The Wi-Fi network of the device at `path`, when it is a wireless card on one.
fn wifi_name(bus: &gio::DBusConnection, path: &str) -> Option<WifiName> {
    let kind = property(bus, path, NM_DEVICE, "DeviceType")?.get::<u32>()?;
    if kind != NM_TYPE_WIFI {
        return None;
    }
    let interface = property(bus, path, NM_DEVICE, "Interface")?.get::<String>()?;
    let access_point = property(bus, path, NM_WIRELESS, "ActiveAccessPoint")?;
    let access_point = access_point.str().filter(|point| *point != "/")?.to_owned();
    let ssid = property(bus, &access_point, NM_ACCESS_POINT, "Ssid")?.get::<Vec<u8>>()?;
    Some(WifiName { interface, ssid })
}

/// One property of a `NetworkManager` object.
fn property(
    bus: &gio::DBusConnection,
    path: &str,
    interface: &str,
    name: &str,
) -> Option<glib::Variant> {
    let arguments = (interface, name).to_variant();
    call(bus, path, PROPERTIES, "Get", Some(&arguments))?
        .try_child_value(0)?
        .as_variant()
}

fn call(
    bus: &gio::DBusConnection,
    path: &str,
    interface: &str,
    method: &str,
    arguments: Option<&glib::Variant>,
) -> Option<glib::Variant> {
    bus.call_sync(
        Some(NM_NAME),
        path,
        interface,
        method,
        arguments,
        None,
        gio::DBusCallFlags::NONE,
        DBUS_TIMEOUT_MS,
        gio::Cancellable::NONE,
    )
    .ok()
}
