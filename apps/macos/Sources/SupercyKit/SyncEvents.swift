import Foundation

/// What sync told the app, one case per `SyncObserver` callback.
public enum SyncEvent: Equatable {
    /// Items arrived or changed; with `writeToClipboard`, the newest added one goes on the clipboard.
    case itemsReceived(added: [String], changed: [String], writeToClipboard: Bool)
    case memberJoined(DeviceInfo)
    /// Another device removed this one; the names (or ids) of the devices that did.
    case thisDeviceRemoved(by: [String])
    case peerPaused(DeviceInfo, PauseReasonName)
    case devicesChanged
    case stateChanged(SyncStateName, connected: UInt32)
}

/// Hands each sync callback to the main queue as a `SyncEvent`. The core calls from its runtime
/// threads; the handler runs later on the main thread, so it may start or stop sync.
public final class MainQueueSyncObserver: SyncObserver, @unchecked Sendable {
    private let handler: (SyncEvent) -> Void

    public init(_ handler: @escaping (SyncEvent) -> Void) {
        self.handler = handler
    }

    public func itemsReceived(added: [String], changed: [String], writeToClipboard: Bool) {
        deliver(.itemsReceived(added: added, changed: changed, writeToClipboard: writeToClipboard))
    }

    public func memberJoined(device: SyncDevice) {
        deliver(.memberJoined(DeviceInfo(device)))
    }

    public func thisDeviceRemoved(removedBy: [String]) {
        deliver(.thisDeviceRemoved(by: removedBy))
    }

    public func peerPaused(device: SyncDevice, reason: PeerPauseReason) {
        deliver(.peerPaused(DeviceInfo(device), PauseReasonName(reason)))
    }

    public func devicesChanged() {
        deliver(.devicesChanged)
    }

    public func syncStateChanged(status: SyncStatus) {
        deliver(.stateChanged(SyncStateName(status.state), connected: status.connected))
    }

    private func deliver(_ event: SyncEvent) {
        let handler = self.handler
        DispatchQueue.main.async { handler(event) }
    }
}

/// A user notification about sync.
public struct SyncNotice: Equatable {
    public let title: String
    public let body: String
    /// Its action opens the devices page.
    public let opensDevices: Bool

    /// The notification `event` calls for, if any: a new device (T9) or a paused device.
    public static func notice(for event: SyncEvent) -> SyncNotice? {
        switch event {
        case let .memberJoined(device):
            return SyncNotice(title: L10n.text(.deviceJoinedTitle), body: SyncFormat.title(of: device), opensDevices: true)
        case let .peerPaused(device, reason):
            return SyncNotice(title: String(format: L10n.text(.devicePausedTitle), SyncFormat.title(of: device)),
                              body: SyncFormat.pauseReason(reason), opensDevices: true)
        default:
            return nil
        }
    }

    /// The text of the alert shown when another device removed this one.
    public static func removedDetail(by names: [String]) -> String {
        let who = names.isEmpty ? L10n.text(.anotherDevice) : names.joined(separator: ", ")
        return String(format: L10n.text(.removedFromSyncDetail), who)
    }
}

/// The newest of the items another device sent, which goes on the clipboard: the core lists them
/// in the order they arrived.
public enum ReceivedItems {
    public static func toWrite(added: [String], writeToClipboard: Bool) -> String? {
        writeToClipboard ? added.last : nil
    }
}
