import Foundation

/// Connects the pasteboard, the core engine and the paste simulation. All clipboard decisions
/// are the core's; this class only moves data and keeps the single tick timer.
public final class ClipboardController {
    public let engine: SupercyEngine
    private let pasteboard: PasteboardReading & PasteboardWriting
    private let reader: SnapshotReader
    private let paster: Pasting
    private let scheduler: Scheduling
    private let clock: Clock
    /// Reads the pasteboard's data and makes the thumbnail, off the main thread in the app.
    private let worker: Working
    private var watcher: PasteboardWatcher!
    private var tickTimer: Cancellable?
    /// Between `start` and `stop`.
    private var started = false
    /// Counts pasteboard changes and own writes; a read whose number is no longer the latest is
    /// thrown away, so a newer change wins.
    private var readGeneration = 0

    /// Called after the history changed (new copy, expiry, ...), on the main thread.
    public var onHistoryChange: (() -> Void)?
    /// Called after an ingest, with the outcome (for the menu bar's latest copy).
    public var onIngest: ((IngestOutcome) -> Void)?

    public init(
        engine: SupercyEngine,
        pasteboard: PasteboardReading & PasteboardWriting,
        frontApp: FrontAppProviding,
        paster: Pasting,
        scheduler: Scheduling,
        clock: Clock,
        worker: Working = InlineWorker()
    ) {
        self.engine = engine
        self.pasteboard = pasteboard
        self.reader = SnapshotReader(pasteboard: pasteboard, frontApp: frontApp)
        self.paster = paster
        self.scheduler = scheduler
        self.clock = clock
        self.worker = worker
        let interval = Double((try? engine.settings().pollIntervalMs) ?? 500) / 1000
        watcher = PasteboardWatcher(pasteboard: pasteboard, scheduler: scheduler, interval: interval) { [weak self] in
            self?.pasteboardChanged()
        }
    }

    /// Starts watching unless recording is paused; runs the first tick.
    public func start() {
        started = true
        if !isPaused { watcher.start() }
        tick()
    }

    public func stop() {
        started = false
        readGeneration += 1
        watcher.stop()
        tickTimer?.cancel()
        tickTimer = nil
    }

    // MARK: Recording

    /// Takes a pasteboard change. The type names come first, on the main thread, and the core
    /// plans the reading: a copy it drops on them alone (paused, skipped, concealed or transient,
    /// ignored type or app) goes to it without its content read. Otherwise only the data the
    /// core uses is read, on the worker, and handed to the core on the main thread unless a newer
    /// change came meanwhile.
    func pasteboardChanged() {
        readGeneration += 1
        let change = reader.change(at: clock.nowMs())
        let plan = capturePlan(change)
        if plan.dropWithoutData != nil {
            ingest(reader.typesOnly(change, wanted: plan.wanted))
            return
        }
        let generation = readGeneration
        let reader = self.reader
        worker.run({ reader.read(change, wanted: plan.wanted) }, then: { [weak self] snapshot in
            guard let self, let snapshot, generation == self.readGeneration else { return }
            self.ingest(snapshot)
        })
    }

    /// The core's plan for `change`. When the core cannot plan, every type is read and the core
    /// decides on the whole content.
    private func capturePlan(_ change: PasteboardChange) -> CapturePlan {
        let plan = try? engine.capturePlan(items: change.types, frontApp: change.frontApp, nowMs: change.capturedAtMs)
        return plan ?? CapturePlan(dropWithoutData: nil, wanted: change.types.map { $0.map { _ in true } })
    }

    /// Records content Supercy made itself (a screenshot) as one history item, as copied from
    /// `source`; with `copy` it also goes on the pasteboard. Recorded once: the watcher accepts
    /// the pasteboard change without reporting it. The core decides as for any copy (pause,
    /// limits, ignore rules).
    public func record(items: [[PasteboardEntry]], source: SourceApp?, copy: Bool) {
        let staging = InMemoryPasteboard()
        staging.write(items: items)
        let snapshot = SnapshotReader(pasteboard: staging, frontApp: NoFrontApp()).snapshot(at: clock.nowMs(), source: source)
        if copy { writeOwn(items) }
        ingest(snapshot)
    }

    /// Records an image Supercy made — a screenshot or an image exported from the editor —
    /// through the core's path for them (D-10): kept while recording is paused and up to 20 MB.
    /// With `copy` it also goes on the pasteboard, recorded once.
    /// `thumbnail` is the image's small PNG when the caller already made it off the main thread.
    /// `annotation` is the editor's source of an edited image, kept so it can be edited again.
    public func recordImage(png: Data, width: Int, height: Int, origin: ImageOrigin, copy: Bool,
                            thumbnail: Data? = nil, annotation: SavedAnnotation? = nil) {
        if copy { writeOwn([[PasteboardEntry(type: PasteboardType.png, data: png)]]) }
        let thumbnail = thumbnail ?? Self.thumbnail(ofPNG: png)
        let image = CapturedImage(format: .png, bytes: png, width: UInt32(clamping: width), height: UInt32(clamping: height),
                                  thumbnail: thumbnail, origin: origin, annotation: annotation)
        guard let result = try? engine.ingestImage(image: image, nowMs: clock.nowMs()) else { return }
        handle(result)
    }

    /// The small PNG the history lists for an image (slow for a large one: call it off the main thread).
    public static func thumbnail(ofPNG png: Data) -> Data? {
        ThumbnailCache.decode(png, maxPixels: SnapshotReader.thumbnailPixels).flatMap(CaptureImage.png)
    }

    private func ingest(_ snapshot: ClipboardSnapshot) {
        guard let result = try? engine.ingest(snapshot: snapshot) else { return }
        handle(result)
    }

    private func handle(_ result: IngestResult) {
        schedule(result.nextTickMs)
        onIngest?(result.outcome)
        switch result.outcome {
        case .stored, .updated: onHistoryChange?()
        default: break
        }
    }

    public var isPaused: Bool {
        (try? engine.pauseStatus(nowMs: clock.nowMs()).paused) ?? false
    }

    /// Pauses recording for `minutes`, or until resumed when `nil`. The pasteboard is not even
    /// checked while paused.
    public func pause(minutes: Int?) {
        let until = minutes.map { clock.nowMs() + UInt64($0) * 60_000 }
        try? engine.pause(untilMs: until)
        watcher.stop()
        schedule(until)
    }

    /// Resumes recording. What was copied during the pause is not recorded.
    public func resume() {
        try? engine.resume()
        if started { watcher.start() }
    }

    public func skipNextCopy() {
        try? engine.skipNext()
    }

    /// Runs time-based work in the core (expiry, end of a timed pause) and schedules the next.
    public func tick() {
        let before = (try? engine.itemCount()) ?? 0
        let next = try? engine.tick(nowMs: clock.nowMs())
        // A timed pause that ended: recording is on again, but the watcher is still stopped.
        let resumed = started && !isPaused && !watcher.isRunning
        if resumed { watcher.start() }
        schedule(next ?? nil)
        if resumed || ((try? engine.itemCount()) ?? 0) != before { onHistoryChange?() }
    }

    private func schedule(_ atMs: UInt64?) {
        tickTimer?.cancel()
        tickTimer = nil
        guard let atMs else { return }
        let delay = Double(atMs.saturatingSubtract(clock.nowMs())) / 1000
        tickTimer = scheduler.after(delay) { [weak self] in self?.tick() }
    }

    public func applyPollInterval(_ ms: UInt32) {
        watcher.setInterval(Double(ms) / 1000)
    }

    // MARK: Choosing an item

    /// Puts `text` on the pasteboard (and, with `record`, into the history as a new item) and,
    /// when `paste` is set and allowed, pastes it. For text edited before pasting.
    public func useText(_ text: String, record: Bool, paste: Bool) -> ChooseResult {
        let items = [[PasteboardEntry(type: PasteboardType.plainText, data: Data(text.utf8))]]
        if record {
            self.record(items: items, source: nil, copy: true)
        } else {
            writeOwn(items)
        }
        return pasteIfAllowed(paste)
    }

    /// Puts item `id` on the pasteboard and, when `paste` is set and allowed, pastes it.
    public func choose(id: String, plainText: Bool, paste: Bool) -> ChooseResult {
        let representations: [PasteRepresentation]
        do {
            representations = try engine.payload(id: id)
        } catch {
            return .failed(String(describing: error))
        }
        writeOwn(PasteboardWriter.items(for: representations, plainText: plainText))
        try? engine.markUsed(id: id, nowMs: clock.nowMs())
        onHistoryChange?()
        return pasteIfAllowed(paste)
    }

    /// Puts an item another device sent on the pasteboard (M3, T13): only on this Mac (never
    /// Universal Clipboard), marked transient and concealed so clipboard tools skip it, and not
    /// recorded again by Supercy (it is in the history already).
    public func writeReceived(id: String) {
        guard let representations = try? engine.payload(id: id) else { return }
        let items = PasteboardWriter.items(for: representations, plainText: false)
            .map { $0 + PasteboardWriter.receivedMarkers }
        pasteboard.writeLocalOnly(items: items)
        acceptOwnWrite()
    }

    /// Puts `items` on the pasteboard without the watcher recording them again.
    private func writeOwn(_ items: [[PasteboardEntry]]) {
        pasteboard.write(items: items)
        acceptOwnWrite()
    }

    /// Accepts what Supercy just wrote without recording it, as the newest change: a read of an
    /// earlier change still running is thrown away.
    private func acceptOwnWrite() {
        readGeneration += 1
        watcher.resync()
    }

    /// Pastes what was just put on the pasteboard when `paste` is set and allowed.
    private func pasteIfAllowed(_ paste: Bool) -> ChooseResult {
        guard paste else { return .copied }
        guard paster.isTrusted else { return .needsAccessibility }
        paster.paste()
        return .pasted
    }
}

/// No front app: for content Supercy made itself, whose source is given explicitly.
private struct NoFrontApp: FrontAppProviding {
    func frontApp() -> SourceApp? { nil }
}

extension UInt64 {
    func saturatingSubtract(_ other: UInt64) -> UInt64 { self > other ? self - other : 0 }
}
