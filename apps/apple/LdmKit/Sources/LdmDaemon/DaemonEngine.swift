import Dispatch
import Foundation
import LdmKit

/// The engine in the background process.
///
/// Uses three connections, each on its own thread or queue: events, commands, and adding downloads,
/// which may have to wait for a slow server.
public final class DaemonEngine: Engine {
    static let commandTimeout: TimeInterval = 30
    static let exitGrace: TimeInterval = 1

    private let commands: CallQueue
    private let adds: CallQueue
    private let follower: Follower

    /// `version` is the one of the engine that came with this app. Another one that is still
    /// running, usually from before an update, is replaced.
    public init(paths: EnginePaths = EnginePaths(), daemon: URL = EnginePaths.daemon(), version: String? = nil) {
        commands = CallQueue(label: "engine-commands", path: paths.socket, timeout: Self.commandTimeout)
        adds = CallQueue(label: "engine-adds", path: paths.socket, timeout: nil)
        follower = Follower(launcher: Launcher(paths: paths, daemon: daemon), version: version)
    }

    /// Connects in the background, starting the engine if necessary, and reconnects from then on.
    public func start(_ receive: @escaping @MainActor @Sendable (EngineMessage) -> Void) {
        follower.start(receive)
    }

    /// Does not wait for the next automatic attempt, and starts an engine that was stopped.
    public func retryNow() {
        follower.retryNow()
    }

    /// Stops the engine and keeps it stopped.
    public func shutDown() async throws(EngineError) {
        follower.stopsDeliberately = true
        do {
            let _: Nothing = try await commands.call("engine.shutdown", Nothing())
        } catch where !error.isGone {
            follower.stopsDeliberately = false
            throw error.forUser
        } catch {}
    }

    /// Gives commands sent just before the app exits a moment to reach the engine.
    public func finish() {
        commands.finish(within: Self.exitGrace)
        adds.finish(within: Self.exitGrace)
    }

    public func add(_ request: AddRequest) async throws(EngineError) -> DownloadID {
        struct Added: Decodable, Sendable {
            var id: DownloadID
        }
        let added: Added = try await call(adds, "download.add", request)
        return added.id
    }

    public func pause(_ id: DownloadID) async throws(EngineError) {
        try await command("download.pause", Target(id: id))
    }

    public func resume(_ id: DownloadID) async throws(EngineError) {
        try await command("download.resume", Target(id: id))
    }

    public func cancel(_ id: DownloadID) async throws(EngineError) {
        try await command("download.cancel", Target(id: id))
    }

    public func remove(_ id: DownloadID, deleteFile: Bool) async throws(EngineError) {
        try await command("download.remove", Target(id: id, delete_file: deleteFile))
    }

    public func setSpeedLimit(_ id: DownloadID, to limit: UInt64) async throws(EngineError) {
        try await command("download.set_speed_limit", Target(id: id, speed_limit: limit))
    }

    public func pauseAll() async throws(EngineError) {
        try await command("download.pause_all", Nothing())
    }

    public func resumeAll() async throws(EngineError) {
        try await command("download.resume_all", Nothing())
    }

    public func clearFinished() async throws(EngineError) {
        try await command("download.clear_finished", Nothing())
    }

    public func updateSettings(_ change: SettingsChange) async throws(EngineError) -> EngineSettings {
        try await call(commands, "settings.update", change)
    }

    /// What it answers also arrives as an event.
    private func command(_ method: String, _ params: some Encodable & Sendable) async throws(EngineError) {
        let _: Nothing = try await call(commands, method, params)
    }

    private func call<Output: Decodable & Sendable>(
        _ queue: CallQueue, _ method: String, _ params: some Encodable & Sendable
    ) async throws(EngineError) -> Output {
        do {
            return try await queue.call(method, params)
        } catch {
            throw error.forUser
        }
    }
}

private struct Target: Encodable, Sendable {
    var id: DownloadID
    var delete_file: Bool?
    var speed_limit: UInt64?
}

/// Runs calls one after the other on a connection that is opened when it is needed.
private final class CallQueue: @unchecked Sendable {
    private let queue: DispatchQueue
    private let path: String
    private let timeout: TimeInterval?
    /// Only touched on `queue`.
    private var connection: CallConnection?

    init(label: String, path: String, timeout: TimeInterval?) {
        queue = DispatchQueue(label: label, qos: .userInitiated)
        self.path = path
        self.timeout = timeout
    }

    func call<Output: Decodable & Sendable>(
        _ method: String, _ params: some Encodable & Sendable
    ) async throws(DaemonError) -> Output {
        let result: Result<Output, DaemonError> = await withCheckedContinuation { continuation in
            queue.async { continuation.resume(returning: self.attempt(method, params)) }
        }
        return try result.get()
    }

    func finish(within grace: TimeInterval) {
        let finished = DispatchSemaphore(value: 0)
        queue.async { finished.signal() }
        _ = finished.wait(timeout: .now() + grace)
    }

    private func attempt<Output: Decodable>(_ method: String, _ params: some Encodable) -> Result<Output, DaemonError> {
        // An idle connection only turns out to be dead when it is used. The engine was restarted
        // since then, so ask the new one.
        if connection != nil {
            let result: Result<Output, DaemonError> = callOnce(method, params)
            guard case .failure(let error) = result, error.isGone else { return result }
        }
        return callOnce(method, params)
    }

    private func callOnce<Output: Decodable>(_ method: String, _ params: some Encodable) -> Result<Output, DaemonError> {
        do throws(DaemonError) {
            if connection == nil { connection = try CallConnection(path: path, timeout: timeout) }
            return .success(try connection!.call(method, params))
        } catch {
            // A late answer would be mistaken for the answer to the next call.
            if case .refused = error {} else { connection = nil }
            return .failure(error)
        }
    }
}
