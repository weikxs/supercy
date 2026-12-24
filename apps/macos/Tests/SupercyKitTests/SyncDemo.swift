import Foundation

/// Demo devices and sync data for the tests and the screenshots (no real names or networks).
enum SyncDemo {
    static let macId = String(repeating: "a", count: 64)
    static let pcId = String(repeating: "b", count: 64)
    static let laptopId = String(repeating: "c", count: 64)
    static let day: UInt64 = 86_400_000

    static func thisMac(now: UInt64) -> DeviceInfo {
        DeviceInfo(id: macId, name: "Demo Mac", shortFingerprint: "3F2A", platform: .macOS, isThisDevice: true,
                   addedById: macId, addedByName: "Demo Mac", joinedAtMs: now - 30 * day, lastSeenMs: nil,
                   online: false, quarantined: false, paused: nil)
    }

    static func pc(now: UInt64) -> DeviceInfo {
        DeviceInfo(id: pcId, name: "Demo PC", shortFingerprint: "91C4", platform: .windows, isThisDevice: false,
                   addedById: macId, addedByName: "Demo Mac", joinedAtMs: now - 20 * day, lastSeenMs: now,
                   online: true, quarantined: false, paused: nil)
    }

    static func laptop(now: UInt64) -> DeviceInfo {
        DeviceInfo(id: laptopId, name: "Demo Laptop", shortFingerprint: "07B9", platform: .linux, isThisDevice: false,
                   addedById: pcId, addedByName: "Demo PC", joinedAtMs: now - 2 * day, lastSeenMs: now - 5 * 60_000,
                   online: false, quarantined: false, paused: .manyDeletes)
    }

    static func overview(now: UInt64) -> SyncOverview {
        SyncOverview(
            state: .running, connected: 1,
            devices: [thisMac(now: now), pc(now: now), laptop(now: now)],
            networks: [NetworkInfo(interface: "en0", name: nil, canApprove: true, approved: true)],
            hidden: [HiddenInfo(id: String(repeating: "d", count: 32), preview: "Meeting notes from example.com",
                                restorableUntilMs: now + 6 * day, deletedBy: "Demo PC")],
            keyProblem: nil
        )
    }

    static let invite = PairingInvite(qrText: "supercy-pair:v1:demo-window:12345678", code: "12345678",
                                      shortFingerprint: "3F2A", windowLabel: "K7QM", expiresAtMs: demoNow + 119_000)

    static func syncDevice(_ info: DeviceInfo) -> SyncDevice {
        SyncDevice(deviceId: info.id, name: info.name, shortFingerprint: info.shortFingerprint,
                   fingerprint: "3F2A 91C4 07B9 D1E0 5A6B 2C3D 4E5F 6071", platform: .windows,
                   isThisDevice: info.isThisDevice, addedById: info.addedById, addedByName: info.addedByName,
                   joinedAtMs: info.joinedAtMs, lastSeenMs: info.lastSeenMs, online: info.online,
                   quarantined: info.quarantined, paused: nil)
    }
}

/// A sync that records the requests and answers with what the test set.
final class FakeSyncControl: SyncControl {
    var overview = SyncOverview.empty
    var pairing = PairingState.idle
    var failure: Error?
    private(set) var requests: [SyncRequest] = []

    func perform(_ request: SyncRequest) throws -> SyncReply {
        requests.append(request)
        if let failure { throw failure }
        switch request {
        case .openPairing:
            pairing = PairingState(role: .opening, phase: .waiting)
        case .joinPairing:
            pairing = PairingState(role: .joining, phase: .waiting)
        case .cancelPairing:
            pairing = pairing.closing(.cancelled)
        case .answerPairing, .pairingState:
            break
        default:
            return SyncReply(overview: overview, pairing: nil)
        }
        return SyncReply(overview: nil, pairing: pairing)
    }
}
