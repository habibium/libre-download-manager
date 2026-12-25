import Foundation
import Observation

/// What a view of a single download shows. Each part changes on its own, so that only the views of what
/// is new are drawn again.
@MainActor
@Observable
public final class DetailsModel {
    /// Turns a series of check marks into one change.
    static let settlingTime = Duration.milliseconds(500)

    public private(set) var speed: SpeedGraph?
    public private(set) var averageSpeed: UInt64 = 0
    public private(set) var peakSpeed: UInt64 = 0
    public private(set) var map: PartMap?
    public private(set) var sources: [SourceSummary] = []
    public private(set) var files: FileTree?
    public private(set) var peers: [Peer] = []
    public private(set) var knownPeers = 0
    public private(set) var checksum: String?
    public private(set) var activeSeconds: UInt64 = 0
    public private(set) var infoHash: String?
    public private(set) var trackers: [String] = []
    public private(set) var media: MediaDetails?

    @ObservationIgnored private let downloads: DownloadsModel
    @ObservationIgnored private var selecting: Task<Void, Never>?
    @ObservationIgnored private var id: DownloadID?

    public init(downloads: DownloadsModel) {
        self.downloads = downloads
    }

    /// Asks the engine about `id` once a second until this is cancelled.
    public func follow(_ id: DownloadID) async {
        if id != self.id { reset() }
        self.id = id
        while !Task.isCancelled {
            if downloads.isOnScreen, let download = downloads.list[id]?.download,
                let details = try? await downloads.engine.details(of: id), !Task.isCancelled
            {
                show(details, of: download, limitOfAll: downloads.currentLimit)
            }
            await Beat.next(after: Beat.interval)
        }
    }

    private func reset() {
        show(DownloadDetails(), of: nil, limitOfAll: 0)
        files = nil
    }

    func show(_ details: DownloadDetails, of download: Download?, limitOfAll: UInt64) {
        let isLive = download.map { $0.connections > 0 || $0.state == .downloading || $0.state == .seeding } ?? false
        let limits = [download?.speedLimit ?? 0, limitOfAll].filter { $0 > 0 }
        let graph = SpeedGraph(
            received: details.speedHistory, sent: details.uploadHistory, limit: isLive ? limits.min() ?? 0 : 0,
            average: details.averageSpeed, isLive: isLive)
        set(\.speed, graph.isEmpty ? nil : graph)
        set(\.averageSpeed, details.averageSpeed)
        set(\.peakSpeed, details.peakSpeed)
        let map = PartMap(cells: details.map, total: download?.total ?? 0, connections: details.connections)
        // A complete map tells nothing that the list does not.
        set(\.map, map.total == 0 || map.isComplete ? nil : map)
        set(\.sources, SourceSummary.all(details.sources))
        set(\.checksum, details.checksum)
        set(\.activeSeconds, details.activeSeconds)
        set(\.media, details.media)

        let torrent = details.torrent
        set(\.peers, torrent?.peers ?? [])
        set(\.knownPeers, max(torrent?.knownPeers ?? 0, torrent?.peers.count ?? 0))
        set(\.infoHash, torrent.flatMap { $0.infoHash.isEmpty ? nil : $0.infoHash })
        set(\.trackers, torrent?.trackers ?? [])
        guard let torrent, !torrent.files.isEmpty else { return }
        if var tree = files, tree.update(torrent.files) {
            set(\.files, tree)
        } else {
            files = FileTree(torrent.files)
        }
    }

    private func set<Value: Equatable>(_ property: ReferenceWritableKeyPath<DetailsModel, Value>, _ value: Value) {
        if self[keyPath: property] != value { self[keyPath: property] = value }
    }

    // MARK: Files

    public func toggleOpen(_ folder: Int) {
        files?.toggleOpen(folder)
    }

    public func toggle(_ node: Int) {
        files?.toggle(node)
        selecting?.cancel()
        guard let id, let chosen = files?.chosen, !chosen.isEmpty else { return }
        selecting = Task { [downloads] in
            try? await Task.sleep(for: Self.settlingTime)
            if Task.isCancelled { return }
            do throws(EngineError) {
                try await downloads.engine.selectFiles(id, chosen)
            } catch {
                downloads.notice = error.message
                // The next answer brings back what the engine really fetches.
                if id == self.id { files = nil }
            }
        }
    }
}

/// A server and what it contributes.
public struct SourceSummary: Sendable, Equatable, Identifiable {
    public let id: Int
    public let host: String
    /// "Mirror · 4 connections"
    public let description: String
    /// Missing while it sends nothing.
    public let speed: String?
    /// Of what has arrived. Missing for the only one, which has everything anyway.
    public let share: Double?
    public let hasTrouble: Bool

    static func all(_ sources: [Source]) -> [SourceSummary] {
        let everything = sources.reduce(0) { $0 + $1.downloaded }
        return sources.enumerated().filter { !$1.host.isEmpty }.map { index, source in
            let hasPart = source.downloaded > 0 || source.state == .active
            return SourceSummary(
                id: index, host: source.host, description: describe(source),
                speed: source.state == .active ? Format.speed(source.speed) : nil,
                share: sources.count > 1 && everything > 0 && hasPart
                    ? Double(source.downloaded) / Double(everything) : nil,
                hasTrouble: source.state == .slow || source.state == .failed)
        }
    }

    private static func describe(_ source: Source) -> String {
        let role =
            switch source.role {
            case .origin: "Original server"
            case .mirror: "Mirror"
            case .proxy: "Proxy"
            }
        let state =
            switch (source.state, source.note) {
            case (.active, _): Format.count(source.connections, "connection", "connections")
            case (_, let note?): note.prefix(1).uppercased() + note.dropFirst()
            case (.slow, _): "Much slower than the others"
            case (.failed, _): "Does not work"
            case (.idle, _): source.downloaded > 0 ? "Not in use now" : "Not needed so far"
            }
        return "\(role) · \(state)"
    }
}
