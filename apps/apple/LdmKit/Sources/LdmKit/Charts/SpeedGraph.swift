/// Speed over the last seconds.
public struct SpeedGraph: Sendable, Equatable {
    public struct Sample: Sendable, Equatable, Identifiable {
        /// Up to now, which is 0.
        public let second: Int
        public let speed: UInt64
        public var id: Int { second }
    }

    public let received: [Sample]
    /// Empty if nothing was sent.
    public let sent: [Sample]
    /// Young downloads have a graph that is as long as their life, rounded up.
    public let seconds: Int
    public let scale: AxisScale
    /// Bytes per second, if there is one that fits on the axis.
    public let limit: UInt64?
    /// The last sample is of this moment, not of the time when the download stopped.
    public let isLive: Bool
    public let description: String

    /// `limit` is `0` for none.
    public init(
        received: [UInt64], sent: [UInt64] = [], limit: UInt64 = 0, average: UInt64? = nil, isLive: Bool = true,
        seconds: Int? = nil
    ) {
        let longest = max(received.count, sent.count)
        let seconds = seconds ?? [60, 120, 300].first { longest <= $0 } ?? 300
        func samples(_ speeds: [UInt64]) -> [Sample] {
            let visible = speeds.suffix(seconds)
            return zip((1 - visible.count)..., visible).map { Sample(second: $0, speed: $1) }
        }
        self.seconds = seconds
        self.received = samples(received)
        self.sent = sent.contains { $0 > 0 } ? samples(sent) : []
        self.isLive = isLive
        let highest = max(received.suffix(seconds).max() ?? 0, sent.suffix(seconds).max() ?? 0)
        // A limit far above the line would press it to the ground.
        let hasRoom = limit > 0 && (highest == 0 || limit <= highest * 2)
        self.limit = hasRoom ? limit : nil
        scale = AxisScale(upTo: max(highest, hasRoom ? limit : 0))

        let now = Format.speed(received.last ?? 0)
        var parts = [isLive ? now : "\(now) at the end"]
        if let average { parts.append("\(Format.speed(average)) on average") }
        if !self.sent.isEmpty { parts.append("\(Format.speed(sent.last ?? 0)) sent") }
        if limit > 0 { parts.append("limited to \(Format.speed(limit))") }
        description = parts.joined(separator: ", ")
    }

    public var isEmpty: Bool { !received.contains { $0.speed > 0 } && sent.isEmpty }

    public var startLabel: String {
        let time = Format.duration(UInt64(seconds))
        return isLive ? "\(time) ago" : "\(time) before the end"
    }

    public var endLabel: String { isLive ? "now" : "end" }

    public func readout(at second: Int) -> Readout {
        let second = min(max(second, 1 - seconds), 0)
        let time = Format.duration(UInt64(-second))
        let title =
            switch (isLive, second) {
            case (true, 0): "Now"
            case (true, _): "\(time) ago"
            case (false, 0): "At the end"
            case (false, _): "\(time) before the end"
            }
        func text(_ samples: [Sample]) -> String {
            sample(samples, at: second).map { Format.speed($0.speed) } ?? "Not running"
        }
        if sent.isEmpty { return Readout(title: title, rows: [.init(value: text(received))]) }
        return Readout(
            title: title,
            rows: [.init(value: text(received), label: "received"), .init(value: text(sent), label: "sent")])
    }

    public func sample(_ samples: [Sample], at second: Int) -> Sample? {
        let index = samples.count - 1 + second
        return samples.indices.contains(index) ? samples[index] : nil
    }
}
