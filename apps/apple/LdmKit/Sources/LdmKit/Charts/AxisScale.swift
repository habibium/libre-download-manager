/// An axis that starts at zero and ends at a round number.
public struct AxisScale: Sendable, Equatable {
    public let top: UInt64
    /// Without the baseline, lowest first.
    public let lines: [UInt64]

    /// The lowest axis with two or three equal steps that has room for `highest`.
    public init(upTo highest: UInt64) {
        guard highest > 0 else {
            self.init(step: 500_000, count: 2)
            return
        }
        // Neither tiny steps nor an overflow.
        let highest = min(max(highest, 1_000), 1_000_000_000_000_000_000)
        var unit: UInt64 = 1
        while true {
            let axes = [10, 20, 25, 50].compactMap { (factor: UInt64) -> AxisScale? in
                let step = unit * factor
                let count = max((highest + step - 1) / step, 2)
                return count <= 3 ? AxisScale(step: step, count: count) : nil
            }
            if let lowest = axes.min(by: { $0.top < $1.top }) {
                self = lowest
                return
            }
            unit *= 10
        }
    }

    private init(step: UInt64, count: UInt64) {
        top = step * count
        lines = (1...count).map { $0 * step }
    }

    /// "20 MB"
    public static func label(_ value: UInt64) -> String { Format.roundSize(value) }
}

/// Exact values of one point of a chart.
public struct Readout: Sendable, Equatable {
    public struct Row: Sendable, Equatable {
        public var value: String
        public var label = ""
    }

    public var title: String
    public var rows: [Row]

    public var spoken: String {
        ([title] + rows.map { $0.label.isEmpty ? $0.value : "\($0.value) \($0.label)" }).joined(separator: ", ")
    }
}
