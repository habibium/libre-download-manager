/// Which stretches of a file are there, and where the connections work.
public struct PartMap: Sendable, Equatable {
    /// Percent; all stretches have the same length.
    public let cells: [UInt8]
    public let total: UInt64
    public let connections: [Connection]
    /// Cells with a connection.
    public let marks: Set<Int>
    public let description: String

    public init(cells: [UInt8], total: UInt64, connections: [Connection]) {
        self.cells = cells
        self.total = total
        self.connections = connections
        marks = Set(connections.map { Self.cell(of: $0.position, total: total, count: cells.count) })

        let percent = cells.reduce(0) { $0 + Int($1) } / max(cells.count, 1)
        var parts = ["\(percent)\(Format.space)% there"]
        // Missing stretches between or after those that are there.
        let gaps = zip([100] + cells, cells).count { $0 == 100 && $1 < 100 }
        if gaps > 0 { parts.append(Format.count(gaps, "gap", "gaps")) }
        if !connections.isEmpty { parts.append(Format.count(connections.count, "connection", "connections")) }
        description = parts.joined(separator: ", ")
    }

    private static func cell(of position: UInt64, total: UInt64, count: Int) -> Int {
        let cell = Double(position) * Double(count) / Double(max(total, 1))
        return min(Int(cell), max(count - 1, 0))
    }

    public var isComplete: Bool { cells.allSatisfy { $0 == 100 } }
    public var hasParts: Bool { cells.contains { (1..<100).contains($0) } }

    /// 64 or 32 in a row, whichever leaves them large enough to be told apart.
    public static func columns(for width: Double) -> Int {
        [64, 32].first { width / Double($0) >= 9 } ?? 16
    }

    public func rows(for width: Double) -> Int {
        let columns = Self.columns(for: width)
        return (cells.count + columns - 1) / columns
    }

    public func readout(at cell: Int) -> Readout {
        func edge(_ cell: Int) -> UInt64 { UInt64(Double(total) * Double(cell) / Double(max(cells.count, 1))) }
        var rows = [Readout.Row(value: "\(cells[cell])\(Format.space)%", label: "there")]
        for connection in connections
        where Self.cell(of: connection.position, total: total, count: cells.count) == cell {
            rows.append(.init(value: Format.speed(connection.speed), label: "connection"))
        }
        return Readout(title: "\(Format.size(edge(cell))) to \(Format.size(edge(cell + 1)))", rows: rows)
    }

    /// "4 connections with 900.0 kB/s to 1.2 MB/s each"
    public var connectionSummary: String? {
        guard let slowest = connections.map(\.speed).min(), let fastest = connections.map(\.speed).max() else {
            return nil
        }
        let (low, high) = (Format.speed(slowest), Format.speed(fastest))
        let count = Format.count(connections.count, "connection", "connections")
        if connections.count == 1 { return "\(count) with \(high)" }
        return low == high ? "\(count) with \(high) each" : "\(count) with \(low) to \(high) each"
    }
}
