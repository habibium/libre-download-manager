import Foundation

@testable import LdmKit

func download(
    _ id: DownloadID, _ state: DownloadState, downloaded: UInt64 = 0, name: String? = nil, total: UInt64? = 100,
    folder: String = "/downloads", error: String? = nil, priority: DownloadPriority = .normal
) -> Download {
    Download(
        id: id, url: "https://example.com/\(id)", filename: name ?? "\(id).iso", directory: folder,
        state: state, total: total, downloaded: downloaded, error: error, priority: priority)
}

let film = [
    TorrentFile(index: 0, path: "Film/Part 10.mkv", size: 100, downloaded: 50),
    TorrentFile(index: 1, path: "Film/Extras/Making of.mkv", size: 40, downloaded: 10),
    TorrentFile(index: 2, path: "Film/Part 2.mkv", size: 60, downloaded: 60),
    TorrentFile(index: 3, path: "Film/Extras/Poster.png", size: 10, selected: false),
]

/// Remembers what it was asked and refuses what it is told to refuse.
@MainActor
final class FakeEngine: Engine {
    private(set) var calls: [String] = []
    private(set) var requests: [AddRequest] = []
    private(set) var changes: [SettingsChange] = []
    var refusals: [String: String] = [:]
    var settings = EngineSettings(downloadDirectory: "/downloads")
    var delay = Duration.zero
    var currentDetails = DownloadDetails()
    var currentStatistics = Statistics()
    var preview = TorrentPreview(name: "Film", files: film)
    private var lastID: DownloadID = 0

    private func record(_ call: String) async throws(EngineError) {
        if delay > .zero { try? await Task.sleep(for: delay) }
        calls.append(call)
        if let reason = refusals[call] { throw EngineError(reason) }
    }

    func add(_ request: AddRequest) async throws(EngineError) -> DownloadID {
        requests.append(request)
        try await record("add \(request.url)")
        lastID += 1
        return lastID
    }

    func pause(_ id: DownloadID) async throws(EngineError) { try await record("pause \(id)") }
    func resume(_ id: DownloadID) async throws(EngineError) { try await record("resume \(id)") }
    func cancel(_ id: DownloadID) async throws(EngineError) { try await record("cancel \(id)") }
    func remove(_ id: DownloadID, deleteFile: Bool) async throws(EngineError) {
        try await record("remove \(id)\(deleteFile ? " with file" : "")")
    }
    nonisolated func post(removing id: DownloadID, deleteFile: Bool) {
        MainActor.assumeIsolated { calls.append("remove \(id)\(deleteFile ? " with file" : "")") }
    }
    func setSpeedLimit(_ id: DownloadID, to limit: UInt64) async throws(EngineError) {
        try await record("limit \(id) to \(limit)")
    }
    func setPriority(_ id: DownloadID, to priority: DownloadPriority) async throws(EngineError) {
        try await record("priority \(id) \(priority)")
    }
    func selectFiles(_ id: DownloadID, _ files: [Int]) async throws(EngineError) {
        try await record("files \(id) \(files)")
    }
    func pauseAll() async throws(EngineError) { try await record("pause all") }
    func resumeAll() async throws(EngineError) { try await record("resume all") }
    func details(of id: DownloadID) async throws(EngineError) -> DownloadDetails {
        try await record("details \(id)")
        return currentDetails
    }
    func statistics() async throws(EngineError) -> Statistics {
        try await record("statistics")
        return currentStatistics
    }
    func inspect(_ torrent: TorrentSource) async throws(EngineError) -> TorrentPreview {
        try await record("inspect")
        return preview
    }
    func updateSettings(_ change: SettingsChange) async throws(EngineError) -> EngineSettings {
        try await record("settings")
        changes.append(change)
        if let value = change.connections { settings.connections = min(value, 32) }
        if let value = change.maxConcurrent { settings.maxConcurrent = value }
        if let value = change.maxRetries { settings.maxRetries = value }
        if let value = change.speedLimit { settings.speedLimit = value }
        if let value = change.uploadLimit { settings.uploadLimit = value }
        if let value = change.downloadDirectory { settings.downloadDirectory = value }
        if let value = change.githubProxies { settings.githubProxies = value }
        return settings
    }
}

@MainActor
func eventually(_ condition: () -> Bool) async -> Bool {
    for _ in 0..<500 {
        if condition() { return true }
        try? await Task.sleep(for: .milliseconds(10))
    }
    return false
}
