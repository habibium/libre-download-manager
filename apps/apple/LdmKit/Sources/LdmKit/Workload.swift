/// What there is to do for the engine, as far as the list knows.
public struct Workload: Sendable, Equatable {
    public private(set) var running = 0
    public private(set) var waiting = 0
    public private(set) var seeding = 0
    /// Bytes that running and waiting downloads still lack.
    public private(set) var needed: UInt64 = 0
    /// At least one of them does not know its size.
    private var isUncertain = false

    public init(_ downloads: some Sequence<Download> = []) {
        for download in downloads {
            switch download.state {
            case .seeding: seeding += 1
            case .queued: waiting += 1
            case let state where state.isActive: running += 1
            default: continue
            }
            if download.state == .seeding { continue }
            if let missing = download.missing { needed += missing } else { isUncertain = true }
        }
    }

    public var isBusy: Bool { running + seeding > 0 }

    /// "3 running, 2 waiting · 4 min left"
    public func summary(speed: UInt64) -> String {
        let counts = [(running, "running"), (waiting, "waiting"), (seeding, "seeding")]
        let text = counts.filter { $0.0 > 0 }.map { "\($0.0)\(Format.space)\($0.1)" }.joined(separator: ", ")
        guard speed > 0, needed > 0, !isUncertain else { return text }
        return "\(text) · \(Format.duration(max(needed / speed, 1)))\(Format.space)left"
    }
}
