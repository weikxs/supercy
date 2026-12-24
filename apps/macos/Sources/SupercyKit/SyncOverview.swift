import Foundation

/// Sync's state, by name: the form that crosses the pipe to the settings process.
public enum SyncStateName: String, Codable, Equatable {
    case notSetUp, off, paused, removed, noApprovedNetwork, running

    public init(_ state: SyncState) {
        switch state {
        case .notSetUp: self = .notSetUp
        case .off: self = .off
        case .paused: self = .paused
        case .removed: self = .removed
        case .noApprovedNetwork: self = .noApprovedNetwork
        case .running: self = .running
        }
    }
}

/// A device's platform, by name.
public enum PlatformName: String, Codable, Equatable {
    case macOS, windows, linux, iOS, android, other

    public init(_ platform: DevicePlatform) {
        switch platform {
        case .macOs: self = .macOS
        case .windows: self = .windows
        case .linux: self = .linux
        case .ios: self = .iOS
        case .android: self = .android
        case .other: self = .other
        }
    }
}

/// Why this device paused sync with another one, by name.
public enum PauseReasonName: String, Codable, Equatable {
    case manyDeletes, evictsLocalHistory

    public init(_ reason: PeerPauseReason) {
        switch reason {
        case .manyDeletes: self = .manyDeletes
        case .evictsLocalHistory: self = .evictsLocalHistory
        }
    }
}

/// Why the group's key could not be renewed, by name.
public enum KeyProblemName: String, Codable, Equatable {
    /// The group used up its keys: pair the devices again.
    case exhausted
    /// Renewing failed; it is tried again at the next change of the group.
    case failed

    public init(_ problem: SyncKeyProblem) {
        switch problem {
        case .exhausted: self = .exhausted
        case .failed: self = .failed
        }
    }
}

/// One device of the sync group, as the devices page shows it.
public struct DeviceInfo: Codable, Equatable, Identifiable {
    public var id: String
    public var name: String?
    public var shortFingerprint: String
    public var platform: PlatformName
    public var isThisDevice: Bool
    public var addedById: String
    public var addedByName: String?
    public var joinedAtMs: UInt64
    public var lastSeenMs: UInt64?
    public var online: Bool
    public var quarantined: Bool
    public var paused: PauseReasonName?
}

extension DeviceInfo {
    public init(_ device: SyncDevice) {
        self.init(id: device.deviceId, name: device.name, shortFingerprint: device.shortFingerprint,
                  platform: PlatformName(device.platform), isThisDevice: device.isThisDevice,
                  addedById: device.addedById, addedByName: device.addedByName, joinedAtMs: device.joinedAtMs,
                  lastSeenMs: device.lastSeenMs, online: device.online, quarantined: device.quarantined,
                  paused: device.paused.map(PauseReasonName.init))
    }

    /// The device added itself: it founded the group.
    public var foundedGroup: Bool { addedById == id }
}

/// The network of one network card, and whether sync may use it.
public struct NetworkInfo: Codable, Equatable {
    public var interface: String
    /// The Wi-Fi name, when known (never on macOS, which needs Location Services for it).
    public var name: String?
    public var canApprove: Bool
    public var approved: Bool
}

extension NetworkInfo {
    public init(_ status: NetworkStatus) {
        let name = status.ssid.flatMap { String(data: $0, encoding: .utf8) }.flatMap { $0.isEmpty ? nil : $0 }
        self.init(interface: status.interface, name: name, canApprove: status.canApprove, approved: status.approved)
    }
}

/// An item another device deleted or cleared here, restorable for a while.
public struct HiddenInfo: Codable, Equatable, Identifiable {
    public var id: String
    public var preview: String
    public var restorableUntilMs: UInt64
    /// The name of the device that deleted it, or the start of its id; `nil` when unknown.
    public var deletedBy: String?
}

extension HiddenInfo {
    /// Characters of a device id shown when the device has no name.
    static let idPrefixLength = 8

    public init(_ hidden: HiddenItem) {
        let deletedBy = hidden.deletedByName ?? hidden.deletedById.map { String($0.prefix(Self.idPrefixLength)) }
        self.init(id: hidden.item.id, preview: hidden.item.preview, restorableUntilMs: hidden.restorableUntilMs,
                  deletedBy: deletedBy)
    }
}

/// Everything the devices page shows.
public struct SyncOverview: Codable, Equatable {
    public var state: SyncStateName
    public var connected: UInt32
    public var devices: [DeviceInfo]
    public var networks: [NetworkInfo]
    public var hidden: [HiddenInfo]
    /// Why the group's key could not be renewed, while that lasts; `nil` when all is well.
    public var keyProblem: KeyProblemName?

    public static let empty = SyncOverview(state: .notSetUp, connected: 0, devices: [], networks: [], hidden: [],
                                           keyProblem: nil)

    /// The device the app runs on, once paired.
    public var thisDevice: DeviceInfo? { devices.first { $0.isThisDevice } }

    /// Paired with at least one other device (or removed from the group, which needs leaving).
    public var isSetUp: Bool { state != .notSetUp }

    /// The other devices of the group.
    public var otherDevices: [DeviceInfo] { devices.filter { !$0.isThisDevice } }
}
