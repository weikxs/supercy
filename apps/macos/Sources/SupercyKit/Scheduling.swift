import Foundation

/// Something that can be cancelled, such as a scheduled timer.
public protocol Cancellable: AnyObject {
    func cancel()
}

/// Runs code later or repeatedly. The app uses `Timer`; tests use `ManualScheduler`.
public protocol Scheduling: AnyObject {
    /// Calls `block` every `interval` seconds until cancelled.
    func every(_ interval: TimeInterval, _ block: @escaping () -> Void) -> Cancellable
    /// Calls `block` once after `delay` seconds unless cancelled.
    func after(_ delay: TimeInterval, _ block: @escaping () -> Void) -> Cancellable
}

/// A clock in milliseconds since 1970.
public protocol Clock: AnyObject {
    func nowMs() -> UInt64
}

/// The system clock.
public final class SystemClock: Clock {
    public init() {}

    public func nowMs() -> UInt64 {
        UInt64(max(0, Date().timeIntervalSince1970 * 1000))
    }
}

/// `Timer`-based scheduling on the main run loop, with a tolerance so the system can batch
/// wake-ups (energy).
public final class TimerScheduler: Scheduling {
    private final class TimerToken: Cancellable {
        let timer: Timer
        init(_ timer: Timer) { self.timer = timer }
        func cancel() { timer.invalidate() }
    }

    public init() {}

    public func every(_ interval: TimeInterval, _ block: @escaping () -> Void) -> Cancellable {
        let timer = Timer(timeInterval: interval, repeats: true) { _ in block() }
        timer.tolerance = interval * 0.2
        RunLoop.main.add(timer, forMode: .common)
        return TimerToken(timer)
    }

    public func after(_ delay: TimeInterval, _ block: @escaping () -> Void) -> Cancellable {
        let timer = Timer(timeInterval: max(0, delay), repeats: false) { _ in block() }
        timer.tolerance = 0.5
        RunLoop.main.add(timer, forMode: .common)
        return TimerToken(timer)
    }
}

/// Runs slow work and hands its result back on the main thread. The app reads the pasteboard on
/// a background queue; tests and the isolated mode run everything at once.
public protocol Working: AnyObject {
    func run<Result>(_ work: @escaping () -> Result, then done: @escaping (Result) -> Void)
}

/// Runs work on one serial background queue (in order) and its result on the main queue.
public final class QueueWorker: Working {
    private let queue: DispatchQueue

    public init(label: String) {
        queue = DispatchQueue(label: label, qos: .userInitiated)
    }

    public func run<Result>(_ work: @escaping () -> Result, then done: @escaping (Result) -> Void) {
        queue.async {
            let result = work()
            DispatchQueue.main.async { done(result) }
        }
    }
}

/// Runs work and its result at once, on the calling thread.
public final class InlineWorker: Working {
    public init() {}

    public func run<Result>(_ work: @escaping () -> Result, then done: @escaping (Result) -> Void) {
        done(work())
    }
}
