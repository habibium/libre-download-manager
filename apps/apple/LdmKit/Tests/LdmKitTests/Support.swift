import Foundation

@testable import LdmKit

func download(_ id: DownloadID, _ state: DownloadState, downloaded: UInt64 = 0, name: String? = nil) -> Download {
    Download(
        id: id, url: "https://example.com/\(id)", filename: name ?? "\(id).iso", directory: "/downloads",
        state: state, total: 100, downloaded: downloaded)
}

/// Remembers what it was asked and refuses what it is told to refuse.
@MainActor
final class FakeEngine: Engine {
    private(set) var calls: [String] = []
    var refusals: [String: String] = [:]
    var settings = EngineSettings(downloadDirectory: "/downloads")
    var delay = Duration.zero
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
    private(set) var requests: [AddRequest] = []

    func pause(_ id: DownloadID) async throws(EngineError) { try await record("pause \(id)") }
    func resume(_ id: DownloadID) async throws(EngineError) { try await record("resume \(id)") }
    func cancel(_ id: DownloadID) async throws(EngineError) { try await record("cancel \(id)") }
    func remove(_ id: DownloadID, deleteFile: Bool) async throws(EngineError) {
        try await record("remove \(id)\(deleteFile ? " with file" : "")")
    }
    func setSpeedLimit(_ id: DownloadID, to limit: UInt64) async throws(EngineError) {
        try await record("limit \(id) to \(limit)")
    }
    func pauseAll() async throws(EngineError) { try await record("pause all") }
    func resumeAll() async throws(EngineError) { try await record("resume all") }
    func clearFinished() async throws(EngineError) { try await record("clear") }
    func updateSettings(_ change: SettingsChange) async throws(EngineError) -> EngineSettings {
        try await record("settings")
        changes.append(change)
        if let value = change.connections { settings.connections = min(value, 32) }
        if let value = change.maxConcurrent { settings.maxConcurrent = value }
        if let value = change.maxRetries { settings.maxRetries = value }
        if let value = change.speedLimit { settings.speedLimit = value }
        if let value = change.downloadDirectory { settings.downloadDirectory = value }
        return settings
    }
    private(set) var changes: [SettingsChange] = []
}

@MainActor
func eventually(_ condition: () -> Bool) async -> Bool {
    for _ in 0..<500 {
        if condition() { return true }
        try? await Task.sleep(for: .milliseconds(10))
    }
    return false
}
