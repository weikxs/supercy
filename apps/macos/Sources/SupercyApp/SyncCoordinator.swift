import AppKit

/// Sync in the main process: hears the core's sync events (on the main thread), reports the
/// network, shows notifications and alerts, and answers the Devices tab through `control`.
final class SyncCoordinator {
    private let engine: SupercyEngine
    let control: EngineSyncControl
    private let notifications = SyncNotifications()
    private var networks: NetworkMonitor?
    private var started = false

    /// Items from other devices arrived or changed; with an id, it goes on the clipboard.
    var onItemsReceived: ((_ toWrite: String?) -> Void)?
    /// Sync's state changed (for the menu).
    var onStateChanged: ((SyncStateName) -> Void)?
    /// Opens the Devices tab of the settings.
    var onOpenDevices: (() -> Void)? {
        didSet { notifications.onOpenDevices = onOpenDevices }
    }

    init(engine: SupercyEngine, clock: Clock) {
        self.engine = engine
        control = EngineSyncControl(engine: engine, clock: clock)
    }

    /// Sync's state now.
    var state: SyncStateName {
        (try? engine.syncStatus()).map { SyncStateName($0.state) } ?? .notSetUp
    }

    func start(settings: Settings) {
        guard !started else { return }
        started = true
        notifications.install()
        engine.setSyncObserver(observer: MainQueueSyncObserver { [weak self] event in self?.handle(event) })
        let monitor = NetworkMonitor { [weak self] observations in self?.report(observations) }
        networks = monitor
        monitor.start()
        settingsChanged(settings)
        onStateChanged?(state)
    }

    func stop() {
        guard started else { return }
        started = false
        control.cancelPairingIfActive()
        networks?.stop()
        networks = nil
        engine.clearSyncObserver()
    }

    /// Asks for permission to notify once sync is on (T9: new devices are announced).
    func settingsChanged(_ settings: Settings) {
        if settings.syncEnabled { notifications.requestPermission() }
        onStateChanged?(state)
    }

    private func report(_ observations: [NetworkObservation]) {
        do {
            _ = try engine.setNetworks(observations: observations)
            control.changed()
        } catch {
            NSLog("Supercy: the network could not be reported to sync: %@", SettingsModel.message(error))
        }
    }

    private func handle(_ event: SyncEvent) {
        if let notice = SyncNotice.notice(for: event) { notifications.show(notice) }
        switch event {
        case let .itemsReceived(added, _, writeToClipboard):
            onItemsReceived?(ReceivedItems.toWrite(added: added, writeToClipboard: writeToClipboard))
        case let .thisDeviceRemoved(names):
            onStateChanged?(state)
            Alerts.inform(.removedFromSyncTitle, detail: SyncNotice.removedDetail(by: names))
        case let .stateChanged(state, _):
            onStateChanged?(state)
        case .memberJoined, .peerPaused, .devicesChanged:
            break
        }
        // The devices page asks again instead of every few seconds.
        control.changed()
    }
}
