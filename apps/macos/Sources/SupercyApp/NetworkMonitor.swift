import Foundation
import SystemConfiguration

/// Reports the network this Mac is on to sync (H7): at start and whenever the primary network
/// changes. The network is identified by its card and the default gateway's hardware address
/// (from the ARP table), never by the Wi-Fi name, which would need Location Services.
final class NetworkMonitor {
    private let onChange: ([NetworkObservation]) -> Void
    private var store: SCDynamicStore?
    private var retry: DispatchWorkItem?
    private var last: [NetworkObservation]?
    /// The router's ARP entry can lag behind a network change: look once more after this delay.
    private static let retryDelay: TimeInterval = 3
    /// Interface states whose change can mean another network.
    private static let interfacePattern = "State:/Network/Interface/[^/]+/IPv4"

    /// `onChange` runs on the main thread with the current observations, when they changed.
    init(onChange: @escaping ([NetworkObservation]) -> Void) {
        self.onChange = onChange
    }

    /// The store's callback holds this monitor unretained: it must not outlive it.
    deinit {
        stop()
    }

    func start() {
        guard store == nil else { return }
        var context = SCDynamicStoreContext(version: 0, info: Unmanaged.passUnretained(self).toOpaque(),
                                            retain: nil, release: nil, copyDescription: nil)
        let callback: SCDynamicStoreCallBack = { _, _, info in
            guard let info else { return }
            Unmanaged<NetworkMonitor>.fromOpaque(info).takeUnretainedValue().changed()
        }
        guard let store = SCDynamicStoreCreate(nil, "Supercy" as CFString, callback, &context) else {
            NSLog("Supercy: network changes cannot be watched")
            report()
            return
        }
        let keys = [NetworkIdentity.globalIPv4Key] as CFArray
        let patterns = [Self.interfacePattern] as CFArray
        guard SCDynamicStoreSetNotificationKeys(store, keys, patterns),
              SCDynamicStoreSetDispatchQueue(store, .main) else {
            NSLog("Supercy: network changes cannot be watched")
            report()
            return
        }
        self.store = store
        report()
    }

    func stop() {
        retry?.cancel()
        retry = nil
        if let store { SCDynamicStoreSetDispatchQueue(store, nil) }
        store = nil
    }

    /// Called on the main queue by the system configuration.
    private func changed() {
        report()
    }

    /// Reports the network when it changed; with `retrying`, looks once more a moment later when
    /// the gateway's address is not known yet.
    private func report(retrying: Bool = true) {
        let observations = current()
        retry?.cancel()
        retry = nil
        if retrying, observations.contains(where: { $0.gatewayMac == nil }) {
            let work = DispatchWorkItem { [weak self] in self?.report(retrying: false) }
            retry = work
            DispatchQueue.main.asyncAfter(deadline: .now() + Self.retryDelay, execute: work)
        }
        guard observations != last else { return }
        last = observations
        onChange(observations)
    }

    /// The primary card's network now.
    private func current() -> [NetworkObservation] {
        let value = store.flatMap { SCDynamicStoreCopyValue($0, NetworkIdentity.globalIPv4Key as CFString) }
            ?? SCDynamicStoreCopyValue(nil, NetworkIdentity.globalIPv4Key as CFString)
        let route = NetworkIdentity.primaryRoute(value as? [String: Any])
        return NetworkIdentity.observation(route: route, arpTable: route?.router == nil ? [] : Self.arpTable())
    }

    /// The routing table's link-layer (ARP) entries for IPv4, as `sysctl` returns them.
    private static func arpTable() -> [UInt8] {
        // CTL_NET, PF_ROUTE, 0, AF_INET, NET_RT_FLAGS, RTF_LLINFO
        var mib: [Int32] = [4, 17, 0, 2, 2, 0x400]
        var size = 0
        guard sysctl(&mib, u_int(mib.count), nil, &size, nil, 0) == 0, size > 0 else { return [] }
        // Entries can be added between the two calls.
        size += size / 4
        var buffer = [UInt8](repeating: 0, count: size)
        guard sysctl(&mib, u_int(mib.count), &buffer, &size, nil, 0) == 0 else { return [] }
        return Array(buffer.prefix(size))
    }
}
