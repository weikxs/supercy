import Foundation

extension Comparable {
    /// The value kept within `limits`.
    public func clamped(to limits: ClosedRange<Self>) -> Self {
        clamped(between: limits.lowerBound, and: limits.upperBound)
    }

    /// The value kept at least `low` and at most `high`; `high` wins when the two cross (a
    /// range there would trap).
    public func clamped(between low: Self, and high: Self) -> Self {
        min(max(self, low), high)
    }
}
