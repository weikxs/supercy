import Foundation

/// What the devices page asks of sync. Switching sync on, pausing it and its other settings go
/// through the settings themselves (`Settings.syncEnabled` and the rest), so there is one copy.
public enum SyncRequest: Codable, Equatable {
    case overview
    case approveNetworks
    case forgetNetworks
    case forgetAllNetworks
    case confirmDevice(id: String)
    case resumeDevice(id: String)
    case removeDevice(id: String)
    case renameThisDevice(name: String)
    case restoreHidden(id: String)
    case leave
    case openPairing(name: String)
    case joinPairing(name: String, code: String, window: String?)
    case answerPairing(matches: Bool)
    case cancelPairing
    case pairingState
}

/// Sync's answer: the page's contents after a change, or the pairing's state for pairing requests.
public struct SyncReply: Codable, Equatable {
    public var overview: SyncOverview?
    public var pairing: PairingState?
}

/// Where the devices page sends its requests: the engine in the main process, or the main process
/// over the pipe when the settings run in their own process.
public protocol SyncControl: AnyObject {
    func perform(_ request: SyncRequest) throws -> SyncReply
}

/// Sync straight from the engine (main process).
public final class EngineSyncControl: SyncControl {
    private let engine: SupercyEngine
    private let clock: Clock
    public let pairing: PairingFlow
    /// How long a pairing window stays open: 0 is the core's default (two minutes).
    private static let pairingWaitSeconds: UInt32 = 0
    /// Called on the main thread when what the devices page shows may have changed: a sync
    /// event, the network, or the pairing. The settings hear it and ask again.
    public var onChange: (() -> Void)?

    public init(engine: SupercyEngine, clock: Clock, pairing: PairingFlow = PairingFlow()) {
        self.engine = engine
        self.clock = clock
        self.pairing = pairing
        pairing.onChange = { [weak self] _ in self?.changed() }
    }

    /// Says that what the devices page shows may have changed.
    public func changed() {
        onChange?()
    }

    public func perform(_ request: SyncRequest) throws -> SyncReply {
        if let state = try pairingStep(request) { return SyncReply(overview: nil, pairing: state) }
        switch request {
        case .approveNetworks: _ = try engine.approveCurrentNetworks()
        case .forgetNetworks: _ = try engine.forgetCurrentNetworks()
        case .forgetAllNetworks: _ = try engine.forgetAllNetworks()
        case let .confirmDevice(id): try engine.confirmDevice(deviceId: id)
        case let .resumeDevice(id): try engine.resumeDevice(deviceId: id)
        case let .removeDevice(id): try engine.removeDevice(deviceId: id)
        case let .renameThisDevice(name): try engine.renameThisDevice(name: name)
        case let .restoreHidden(id): try engine.restoreHidden(id: id, nowMs: clock.nowMs())
        case .leave: try engine.leaveSync()
        default: break
        }
        return SyncReply(overview: try overview(), pairing: nil)
    }

    /// Runs a pairing request; `nil` for any other request.
    private func pairingStep(_ request: SyncRequest) throws -> PairingState? {
        switch request {
        case let .openPairing(name):
            let observer = pairing.begin(.opening)
            do {
                let invite = try engine.openPairingWindow(deviceName: name, waitSeconds: Self.pairingWaitSeconds,
                                                          observer: observer)
                pairing.opened(invite)
            } catch {
                pairing.reset()
                throw error
            }
        case let .joinPairing(name, code, window):
            let observer = pairing.begin(.joining, code: code)
            do {
                try engine.joinPairing(deviceName: name, codeOrQr: code, window: window, observer: observer)
            } catch {
                pairing.reset()
                throw error
            }
        case let .answerPairing(matches):
            try engine.confirmPairing(matches: matches)
            pairing.answered(matches: matches)
        case .cancelPairing:
            engine.cancelPairing()
            pairing.cancelled()
        case .pairingState:
            break
        default:
            return nil
        }
        return pairing.state
    }

    /// Cancels a pairing in progress (the settings window closed).
    public func cancelPairingIfActive() {
        guard pairing.state.isActive else { return }
        engine.cancelPairing()
        pairing.reset()
    }

    /// Everything the devices page shows.
    public func overview() throws -> SyncOverview {
        let status = try engine.syncStatus()
        return SyncOverview(state: SyncStateName(status.state), connected: status.connected,
                            devices: try engine.syncDevices().map(DeviceInfo.init),
                            networks: try engine.networks().map(NetworkInfo.init),
                            hidden: try engine.recentlyHidden().map(HiddenInfo.init),
                            keyProblem: engine.syncKeyProblem().map(KeyProblemName.init))
    }
}

/// The settings process's sync: sends each request to the main process and waits for the answer.
/// The main process also says, unasked, when sync changed (`SettingsChannel.syncChangedMessage`).
public final class RemoteSyncControl: SyncControl {
    private let send: (String) -> Void
    private let receive: () -> String?

    public init(send: @escaping (String) -> Void, receive: @escaping () -> String?) {
        self.send = send
        self.receive = receive
    }

    public func perform(_ request: SyncRequest) throws -> SyncReply {
        send(try SettingsChannel.syncMessage(request))
        let fields = try SettingsChannel.reply(receive(), type: "synced")
        return try SettingsChannel.decode(SyncReply.self, from: fields["reply"])
    }
}

extension SettingsChannel {
    /// `{"type":"sync","request":{…}}`
    public static func syncMessage(_ request: SyncRequest) throws -> String {
        line(["type": "sync", "request": try jsonObject(request)])
    }

    /// The main process's answer to a sync request: `{"type":"synced","reply":{…}}`.
    static func handleSync(_ object: [String: Any], sync: SyncControl) throws -> String {
        let request = try decode(SyncRequest.self, from: object["request"])
        return line(["type": "synced", "reply": try jsonObject(try sync.perform(request))])
    }

    /// `{"type":"syncChanged"}`: the main process tells the settings process, unasked, that what
    /// the devices page shows may have changed. Never an answer to a request.
    public static let syncChangedMessage = line(["type": "syncChanged"])

    /// Whether `text` is `syncChangedMessage` (and so no answer to a request).
    public static func isSyncChanged(_ text: String) -> Bool {
        object(text)?["type"] as? String == "syncChanged"
    }

    static func jsonObject<T: Encodable>(_ value: T) throws -> Any {
        try JSONSerialization.jsonObject(with: JSONEncoder().encode(value))
    }

    static func decode<T: Decodable>(_ type: T.Type, from object: Any?) throws -> T {
        guard let object, JSONSerialization.isValidJSONObject(object) else {
            throw SettingsChannelError(message: "unreadable sync message")
        }
        do {
            return try JSONDecoder().decode(type, from: JSONSerialization.data(withJSONObject: object))
        } catch {
            throw SettingsChannelError(message: "unreadable sync message")
        }
    }
}
