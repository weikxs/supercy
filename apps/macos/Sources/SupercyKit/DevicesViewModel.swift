import Combine
import Foundation

/// The devices page and the pairing window: what sync shows and the person's requests. Sync
/// changes on its own (devices come online, items are deleted elsewhere, a pairing moves on):
/// the main process says so (`syncChanged`), and the page or the pairing asks again then. While
/// the page is shown it also asks every half minute, for anything that changed without a word.
public final class DevicesViewModel: ObservableObject {
    @Published public private(set) var overview: SyncOverview = .empty
    @Published public private(set) var pairing: PairingState = .idle
    @Published public private(set) var error: String?
    /// The pairing window is shown.
    @Published public private(set) var isPairingShown = false
    /// The name this device gets when it pairs (editable; only ever sent to the core).
    @Published public var deviceName: String

    private let control: SyncControl
    private let scheduler: Scheduling
    private let clock: Clock
    private var refreshTimer: Cancellable?
    /// A pending answer to `syncChanged`: a burst of changes is asked about once.
    private var changeTimer: Cancellable?
    /// This device's name in the group, as last loaded.
    private var knownName: String?
    static let refreshInterval: TimeInterval = 30
    /// How long `syncChanged` waits for more changes before asking.
    static let changeDelay: TimeInterval = 0.1

    /// `suggestedName` is the computer's name, offered as this device's name before pairing.
    public init(control: SyncControl, scheduler: Scheduling, clock: Clock, suggestedName: String?) {
        self.control = control
        self.scheduler = scheduler
        self.clock = clock
        deviceName = SyncFormat.suggestedName(suggestedName)
    }

    public func nowMs() -> UInt64 { clock.nowMs() }

    // MARK: The page

    /// The page appeared: load it and keep it current.
    public func appeared() {
        refresh()
        refreshTimer?.cancel()
        refreshTimer = scheduler.every(Self.refreshInterval) { [weak self] in self?.refresh(quietly: true) }
    }

    /// The page went away: stop asking.
    public func disappeared() {
        refreshTimer?.cancel()
        refreshTimer = nil
    }

    /// The main process says sync changed: asks again shortly (once for a burst) for what is
    /// shown, the page or the pairing; nothing when neither is.
    public func syncChanged() {
        guard changeTimer == nil, refreshTimer != nil || pairing.isActive else { return }
        changeTimer = scheduler.after(Self.changeDelay) { [weak self] in
            guard let self else { return }
            self.changeTimer = nil
            self.pollPairing()
            if self.refreshTimer != nil { self.refresh(quietly: true) }
        }
    }

    /// Loads the page again; `quietly` keeps an error shown by the person's last request.
    public func refresh(quietly: Bool = false) {
        run(.overview, quietly: quietly)
        // This device's name replaces the suggestion once known, and again only when it changes,
        // so a name being typed is kept.
        if let name = overview.thisDevice?.name, !name.isEmpty, name != knownName {
            knownName = name
            deviceName = name
        }
    }

    public func approveNetworks() { run(.approveNetworks) }
    public func forgetNetworks() { run(.forgetNetworks) }
    public func forgetAllNetworks() { run(.forgetAllNetworks) }
    public func confirm(_ device: DeviceInfo) { run(.confirmDevice(id: device.id)) }
    public func resume(_ device: DeviceInfo) { run(.resumeDevice(id: device.id)) }
    public func remove(_ device: DeviceInfo) { run(.removeDevice(id: device.id)) }
    public func restore(_ item: HiddenInfo) { run(.restoreHidden(id: item.id)) }
    public func leave() { run(.leave) }

    /// Renames this device to `deviceName`.
    public func renameThisDevice() {
        guard let name = validName() else { return }
        run(.renameThisDevice(name: name))
    }

    /// The network of the page: the first network card's (macOS reports the primary one).
    public var currentNetwork: NetworkInfo? { overview.networks.first }

    /// Whether `forget all` has anything to do: sync is set up.
    public var canForgetAllNetworks: Bool { overview.isSetUp }

    // MARK: Pairing

    /// Opens a pairing window for another device to join ("Add a device…").
    public func addDevice() {
        guard let name = validName() else { return }
        run(.openPairing(name: name))
        if pairing.isActive { showPairing() }
    }

    /// Shows the window to type another device's code ("Join a device…").
    public func startJoining() {
        pairing = .idle
        error = nil
        showPairing()
    }

    /// Joins the window that shows `code` (or the QR code's text); `window` picks one of several.
    public func join(code: String, window: String? = nil) {
        let trimmed = code.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, let name = validName() else { return }
        run(.joinPairing(name: name, code: trimmed, window: window))
    }

    /// Joins the window the person chose among several, by its window code.
    public func choose(_ window: PairingState.Window) {
        guard let code = pairing.code else { return }
        join(code: code, window: window.label)
    }

    /// The person's answer to the check code.
    public func answer(matches: Bool) {
        run(.answerPairing(matches: matches))
    }

    /// Cancel (while pairing) or Done (after it): closes the window.
    public func closePairing() {
        if pairing.isActive { run(.cancelPairing) }
        isPairingShown = false
        pairing = .idle
        refresh()
    }

    /// Asks for the pairing's state (after the main process said it changed).
    public func pollPairing() {
        guard pairing.isActive else { return }
        run(.pairingState, quietly: true)
    }

    private func showPairing() {
        isPairingShown = true
    }

    // MARK: Requests

    /// `deviceName` trimmed, or `nil` (with the reason shown) when it cannot be a device name.
    private func validName() -> String? {
        let name = deviceName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, name.count <= SyncFormat.maxNameLength else {
            error = L10n.text(.deviceNameInvalid)
            return nil
        }
        return name
    }

    private func run(_ request: SyncRequest, quietly: Bool = false) {
        do {
            let reply = try control.perform(request)
            if let overview = reply.overview, overview != self.overview { self.overview = overview }
            if let pairing = reply.pairing, pairing != self.pairing { self.pairing = pairing }
            if !quietly { error = nil }
        } catch {
            self.error = SettingsModel.message(error)
        }
    }
}
