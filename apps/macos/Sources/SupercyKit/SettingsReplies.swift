import Foundation

/// The settings process's end of the pipe: numbers each request (see `SettingsChannel.tagged`)
/// and waits for the answer carrying that number. An answer that comes after its request was
/// given up on is dropped, so it is never taken for the answer to a later request.
public final class SettingsReplies {
    /// How long a request waits for its answer (the main process answers at once).
    public static let defaultTimeout: TimeInterval = 5

    private let write: (String) -> Void
    private let timeout: TimeInterval
    private let condition = NSCondition()
    private var lastId: UInt64 = 0
    private var awaited: UInt64?
    private var answer: String?

    /// `write` sends a line to the main process.
    public init(write: @escaping (String) -> Void, timeout: TimeInterval = SettingsReplies.defaultTimeout) {
        self.write = write
        self.timeout = timeout
    }

    /// Sends a request under a new number; the next `receive` waits for its answer.
    public func send(_ line: String) {
        condition.lock()
        lastId &+= 1
        let id = lastId
        awaited = id
        answer = nil
        condition.unlock()
        write(SettingsChannel.tagged(line, id: id))
    }

    /// The answer to the request sent last, or `nil` when none came in time.
    public func receive() -> String? {
        condition.lock()
        defer { condition.unlock() }
        let deadline = Date(timeIntervalSinceNow: timeout)
        while answer == nil, awaited != nil {
            if !condition.wait(until: deadline) { break }
        }
        let result = answer
        answer = nil
        awaited = nil
        return result
    }

    /// Takes a line from the main process (on any thread). Kept only when it answers the
    /// request awaited; anything else (a late answer, a line without a number) is dropped.
    public func deliver(_ line: String) {
        guard let id = SettingsChannel.requestId(line) else { return }
        condition.lock()
        defer { condition.unlock() }
        guard id == awaited, answer == nil else { return }
        answer = line
        condition.signal()
    }
}
