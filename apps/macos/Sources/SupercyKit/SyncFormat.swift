import Foundation

/// The texts of the devices page, the pairing window, the menu and the notifications.
public enum SyncFormat {
    private static let msPerMinute: UInt64 = 60_000
    private static let minutesPerHour: UInt64 = 60
    private static let hoursPerDay: UInt64 = 24

    /// "Demo Mac · 3F2A": the name and the short fingerprint that tells same-named devices apart.
    public static func title(of device: DeviceInfo) -> String {
        title(name: device.name, shortFingerprint: device.shortFingerprint)
    }

    public static func title(name: String?, shortFingerprint: String) -> String {
        let shown = name.flatMap { $0.isEmpty ? nil : $0 } ?? L10n.text(.unnamedDevice)
        return "\(shown) · \(shortFingerprint)"
    }

    public static func platform(_ platform: PlatformName) -> String {
        switch platform {
        case .macOS: return "macOS"
        case .windows: return "Windows"
        case .linux: return "Linux"
        case .iOS: return "iOS"
        case .android: return "Android"
        case .other: return L10n.text(.otherPlatform)
        }
    }

    /// "1:59": minutes and seconds left (rounded up), never negative.
    public static func countdown(untilMs: UInt64, nowMs: UInt64) -> String {
        let remainingMs = untilMs.saturatingSubtract(nowMs)
        let seconds = (remainingMs + 999) / 1000
        return String(format: "%d:%02d", Int(seconds / 60), Int(seconds % 60))
    }

    /// A pairing code as people read it: "1234 5678" for eight digits.
    public static func code(_ code: String) -> String {
        guard code.count == 8 else { return code }
        return "\(code.prefix(4)) \(code.suffix(4))"
    }

    /// "5 min ago", "3 h ago", "2 d ago", or "just now".
    public static func ago(_ ms: UInt64, nowMs: UInt64) -> String {
        let minutes = nowMs.saturatingSubtract(ms) / msPerMinute
        if minutes < 1 { return L10n.text(.justNow) }
        if minutes < minutesPerHour { return String(format: L10n.text(.minutesAgo), Int(minutes)) }
        let hours = minutes / minutesPerHour
        if hours < hoursPerDay { return String(format: L10n.text(.hoursAgo), Int(hours)) }
        return String(format: L10n.text(.daysAgo), Int(hours / hoursPerDay))
    }

    /// Whether the device is connected now, or when it was last heard from.
    public static func presence(of device: DeviceInfo, nowMs: UInt64) -> String {
        if device.isThisDevice { return L10n.text(.thisDevice) }
        if device.online { return L10n.text(.online) }
        guard let seen = device.lastSeenMs else { return L10n.text(.notSeenYet) }
        return String(format: L10n.text(.lastSeen), ago(seen, nowMs: nowMs))
    }

    /// "Added by Demo Mac · joined 20 Dec 2026", or "Started the group · …" for the founder.
    public static func origin(of device: DeviceInfo, in devices: [DeviceInfo]) -> String {
        let joined = String(format: L10n.text(.joinedOn), date(device.joinedAtMs))
        if device.foundedGroup { return "\(L10n.text(.foundedGroup)) · \(joined)" }
        let adder = devices.first { $0.id == device.addedById }
        let name = adder.map(title(of:)) ?? device.addedByName ?? L10n.text(.anotherDevice)
        return "\(String(format: L10n.text(.addedBy), name)) · \(joined)"
    }

    public static func pauseReason(_ reason: PauseReasonName) -> String {
        switch reason {
        case .manyDeletes: return L10n.text(.pausedManyDeletes)
        case .evictsLocalHistory: return L10n.text(.pausedEvicts)
        }
    }

    /// "Deleted on Demo PC · restorable until 27 Dec 2026".
    public static func hidden(_ item: HiddenInfo) -> String {
        let until = String(format: L10n.text(.restorableUntil), date(item.restorableUntilMs))
        guard let who = item.deletedBy else { return until }
        return "\(String(format: L10n.text(.deletedOn), who)) · \(until)"
    }

    /// The state line of the devices page.
    public static func state(_ state: SyncStateName, connected: UInt32) -> String {
        switch state {
        case .notSetUp: return L10n.text(.syncNotSetUp)
        case .off: return L10n.text(.syncStateOff)
        case .paused: return L10n.text(.syncStatePaused)
        case .removed: return L10n.text(.syncStateRemoved)
        case .noApprovedNetwork: return L10n.text(.syncStateNoNetwork)
        case .running: return String(format: L10n.text(.syncStateRunning), Int(connected))
        }
    }

    /// What to do about the group's key problem (shown under the state line).
    public static func keyProblem(_ problem: KeyProblemName) -> String {
        switch problem {
        case .exhausted: return L10n.text(.syncKeyExhausted)
        case .failed: return L10n.text(.syncKeyFailed)
        }
    }

    /// The menu bar menu's item ("Sync: On", "Sync: Paused", "Sync: Off"); `nil` before pairing.
    public static func menuTitle(_ state: SyncStateName) -> String? {
        switch state {
        case .notSetUp: return nil
        case .running, .noApprovedNetwork: return L10n.text(.menuSyncOn)
        case .paused: return L10n.text(.menuSyncPaused)
        case .off, .removed: return L10n.text(.menuSyncOff)
        }
    }

    /// What the current network means for sync.
    public static func network(_ network: NetworkInfo) -> String {
        let name = network.name.map { "“\($0)” (\(network.interface))" } ?? network.interface
        if !network.canApprove { return String(format: L10n.text(.networkUnidentified), name) }
        return String(format: L10n.text(network.approved ? .networkApproved : .networkNotApproved), name)
    }

    /// Why a pairing ended.
    public static func closeReason(_ reason: PairingCloseName) -> String {
        L10n.text(closeKeys[reason] ?? .pairingFailed)
    }

    private static let closeKeys: [PairingCloseName: L10nKey] = [
        .expired: .pairingExpired, .tooManyWrongCodes: .pairingTooManyWrongCodes, .wrongCode: .pairingWrongCode,
        .fingerprintMismatch: .pairingMismatch, .confirmTimeout: .pairingConfirmTimeout, .timeout: .pairingTimeout,
        .busy: .pairingBusy, .unreachable: .pairingUnreachable, .severalWindows: .pairingSeveralWindows,
        .deviceRemoved: .pairingDeviceRemoved, .alreadyMember: .pairingAlreadyMember, .groupFull: .pairingGroupFull,
        .versionMismatch: .pairingVersionMismatch, .wrongDevice: .pairingWrongDevice, .cancelled: .pairingCancelled,
        .failed: .pairingFailed,
    ]

    /// The suggested name of this device: the computer's name, cut to the 32 characters a device
    /// name may have, without control characters. Only a suggestion the person can change.
    public static func suggestedName(_ computerName: String?) -> String {
        let cleaned = (computerName ?? "").unicodeScalars.filter { !CharacterSet.controlCharacters.contains($0) }
        let text = String(String.UnicodeScalarView(cleaned)).trimmingCharacters(in: .whitespaces)
        return String(text.prefix(maxNameLength))
    }

    /// The longest device name the core accepts.
    public static let maxNameLength = 32

    /// A day as the person's language writes it.
    static func date(_ ms: UInt64) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: L10n.language.localization)
        formatter.dateStyle = .medium
        formatter.timeStyle = .none
        return formatter.string(from: Date(timeIntervalSince1970: Double(ms) / 1000))
    }
}
