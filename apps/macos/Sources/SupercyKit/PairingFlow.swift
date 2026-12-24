import Foundation

/// Why a pairing ended without a new device, by name.
public enum PairingCloseName: String, Codable, Equatable {
    case expired, tooManyWrongCodes, wrongCode, fingerprintMismatch, confirmTimeout, timeout, busy
    case unreachable, severalWindows, deviceRemoved, alreadyMember, groupFull, versionMismatch, wrongDevice
    case cancelled, failed

    public init(_ reason: PairingCloseReason) {
        switch reason {
        case .expired: self = .expired
        case .tooManyWrongCodes: self = .tooManyWrongCodes
        case .wrongCode: self = .wrongCode
        case .fingerprintMismatch: self = .fingerprintMismatch
        case .confirmTimeout: self = .confirmTimeout
        case .timeout: self = .timeout
        case .busy: self = .busy
        case .unreachable: self = .unreachable
        case .severalWindows: self = .severalWindows
        case .deviceRemoved: self = .deviceRemoved
        case .alreadyMember: self = .alreadyMember
        case .groupFull: self = .groupFull
        case .versionMismatch: self = .versionMismatch
        case .wrongDevice: self = .wrongDevice
        case .cancelled: self = .cancelled
        case .failed: self = .failed
        }
    }
}

/// Where a pairing is, as the pairing window shows it. It lives in the main process (which hears
/// the core's events) and crosses the pipe to the settings process.
public struct PairingState: Codable, Equatable {
    public enum Role: String, Codable, Equatable {
        /// This device opened a window and shows its code.
        case opening
        /// This device joins another device's window with its code.
        case joining
    }

    public enum Phase: String, Codable, Equatable {
        /// No pairing.
        case idle
        /// The window is open (opening) or the code was sent (joining).
        case waiting
        /// The check code waits for the person's answer.
        case confirm
        /// The person answered "they match"; waiting for the other screen.
        case answered
        /// Several windows answered a typed code: choose one.
        case choose
        /// The devices are paired.
        case paired
        /// It ended without a new device.
        case closed
    }

    /// The pairing window's invite (opening side).
    public struct Invite: Codable, Equatable {
        public var qrText: String
        public var code: String
        public var shortFingerprint: String
        /// The window code the other device picks when several windows answer its code.
        public var windowLabel: String
        public var expiresAtMs: UInt64
    }

    /// The other device as the check code step shows it.
    public struct Peer: Codable, Equatable {
        public var name: String
        public var platform: PlatformName
        /// The other device's full fingerprint.
        public var fingerprint: String
        /// This device's full fingerprint, which the other device shows.
        public var ownFingerprint: String
        public var checkCode: String
    }

    /// A pairing window found for a typed code, named by its window code.
    public struct Window: Codable, Equatable, Identifiable {
        public var label: String
        public var remainingSeconds: UInt32
        public var id: String { label }
    }

    public var role: Role?
    public var phase: Phase
    public var invite: Invite?
    /// A device connected to the window (opening side).
    public var peerConnected = false
    /// Wrong codes tried against the window (opening side; three close it).
    public var wrongCodes = 0
    /// Another device tried to connect while this window was pairing (opening side).
    public var otherDeviceRefused = false
    public var peer: Peer?
    public var windows: [Window] = []
    /// The code typed to join, kept to join again with a chosen window.
    public var code: String?
    public var paired: DeviceInfo?
    public var closeReason: PairingCloseName?

    public static let idle = PairingState(role: nil, phase: .idle)

    /// Waiting for the core, or for the person: the window stays open.
    public var isActive: Bool { phase != .idle && phase != .paired && phase != .closed }

    /// The state after the core's `event`.
    public func applying(_ event: PairingEvent) -> PairingState {
        var next = self
        switch event {
        case .peerConnected:
            next.peerConnected = true
        case .wrongCode:
            next.wrongCodes += 1
        case .otherDeviceRefused:
            next.otherDeviceRefused = true
        case let .confirmFingerprint(peerName, peerPlatform, fingerprint, ownFingerprint, checkCode):
            next.phase = .confirm
            next.peer = Peer(name: peerName, platform: PlatformName(peerPlatform), fingerprint: fingerprint,
                             ownFingerprint: ownFingerprint, checkCode: checkCode)
        case let .chooseWindow(windows):
            next.phase = .choose
            next.windows = windows.map { Window(label: $0.label, remainingSeconds: $0.remainingSeconds) }
        case let .paired(device):
            next.phase = .paired
            next.paired = DeviceInfo(device)
        case let .closed(reason):
            return closing(PairingCloseName(reason))
        }
        return next
    }

    /// The state after the pairing closed for `reason`: a finished pairing stays finished, and
    /// "several windows" keeps the list to choose from.
    public func closing(_ reason: PairingCloseName) -> PairingState {
        if phase == .paired || phase == .idle { return self }
        if reason == .severalWindows && !windows.isEmpty {
            var next = self
            next.phase = .choose
            return next
        }
        var next = self
        next.phase = .closed
        next.closeReason = reason
        return next
    }
}

/// The pairing in progress, fed by the core's events. Main thread only: the observer it hands
/// out moves each event to the main queue, and events of an earlier pairing are dropped.
public final class PairingFlow {
    public private(set) var state = PairingState.idle
    /// Called on the main thread after the state changed.
    public var onChange: ((PairingState) -> Void)?
    private var generation = 0

    public init() {}

    /// The number of the current pairing: events carry the number they were started with.
    var currentGeneration: Int { generation }

    /// Starts a pairing as `role`; returns the observer to hand to the core.
    public func begin(_ role: PairingState.Role, code: String? = nil) -> PairingObserver {
        generation += 1
        var next = PairingState(role: role, phase: .waiting)
        next.code = code
        update(next)
        let current = generation
        return MainQueuePairingObserver { [weak self] event in self?.receive(event, generation: current) }
    }

    /// The window opened with `invite`.
    public func opened(_ invite: PairingInvite) {
        var next = state
        next.invite = PairingState.Invite(qrText: invite.qrText, code: invite.code,
                                          shortFingerprint: invite.shortFingerprint, windowLabel: invite.windowLabel,
                                          expiresAtMs: invite.expiresAtMs)
        update(next)
    }

    /// The person answered the check code.
    public func answered(matches: Bool) {
        guard state.phase == .confirm else { return }
        var next = state
        if matches {
            next.phase = .answered
        } else {
            next = next.closing(.fingerprintMismatch)
        }
        update(next)
    }

    /// The person cancelled: later events of this pairing are dropped.
    public func cancelled() {
        guard state.isActive else { return }
        generation += 1
        update(state.closing(.cancelled))
    }

    /// Forgets the pairing (the window closed, or it could not start).
    public func reset() {
        generation += 1
        update(.idle)
    }

    func receive(_ event: PairingEvent, generation: Int) {
        guard generation == self.generation else { return }
        update(state.applying(event))
    }

    private func update(_ next: PairingState) {
        guard next != state else { return }
        state = next
        onChange?(next)
    }
}

/// Hands the core's pairing events to the main queue (the core calls from its own threads, and
/// nothing may start or stop sync inside the callback).
final class MainQueuePairingObserver: PairingObserver, @unchecked Sendable {
    private let handler: (PairingEvent) -> Void

    init(_ handler: @escaping (PairingEvent) -> Void) {
        self.handler = handler
    }

    func pairingEvent(event: PairingEvent) {
        let handler = self.handler
        DispatchQueue.main.async { handler(event) }
    }
}
