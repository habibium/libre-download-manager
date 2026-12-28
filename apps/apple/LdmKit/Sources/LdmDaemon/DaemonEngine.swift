import Dispatch
import Foundation
import LdmKit

/// The engine in the background process.
///
/// Uses several connections, each on its own thread or queue: events, commands, questions that are
/// repeated all the time, and adding downloads, which may have to wait for a slow server.
public final class DaemonEngine: Engine {
    static let commandTimeout: TimeInterval = 30
    static let questionTimeout: TimeInterval = 10
    /// The list of files behind a magnet link comes from other people.
    static let inspectionTimeout: TimeInterval = 180
    /// Moving a file to another drive copies it.
    static let fileTimeout: TimeInterval = 3600
    static let exitGrace: TimeInterval = 1

    private let commands: CallQueue
    private let questions: CallQueue
    private let adds: CallQueue
    private let path: String
    let follower: Follower

    public var abilities: Abilities { .computer }

    /// `version` is the one of the engine that came with this app. Another one that is still
    /// running, usually from before an update, is replaced.
    public init(paths: EnginePaths = EnginePaths(), daemon: URL = EnginePaths.daemon(), version: String? = nil) {
        commands = CallQueue(label: "engine-commands", path: paths.socket, timeout: Self.commandTimeout)
        questions = CallQueue(label: "engine-questions", path: paths.socket, timeout: Self.questionTimeout)
        path = paths.socket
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
        } catch  where !error.isGone {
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

    public func post(removing id: DownloadID, deleteFile: Bool) {
        commands.post("download.remove", Target(id: id, delete_file: deleteFile))
    }

    public func setPriority(_ id: DownloadID, to priority: DownloadPriority) async throws(EngineError) {
        try await command("download.set_priority", Target(id: id, priority: priority))
    }

    public func selectFiles(_ id: DownloadID, _ files: [Int]) async throws(EngineError) {
        try await command("download.select_files", Target(id: id, files: files))
    }

    public func details(of id: DownloadID) async throws(EngineError) -> DownloadDetails {
        try await call(questions, "download.details", Target(id: id))
    }

    public func statistics() async throws(EngineError) -> Statistics {
        try await call(questions, "stats.get", Nothing())
    }

    public func inspect(_ torrent: TorrentSource) async throws(EngineError) -> TorrentPreview {
        struct Question: Encodable, Sendable {
            var url: String?
            var torrent: String?
        }
        let question =
            switch torrent {
            case .link(let link): Question(url: link)
            case .file(let content): Question(torrent: content)
            }
        return try await callAlone("torrent.inspect", question, timeout: Self.inspectionTimeout)
    }

    public func move(_ id: DownloadID, to place: QueueMove) async throws(EngineError) {
        struct Move: Encodable, Sendable {
            var id: DownloadID
            var to: QueueMove
        }
        try await command("download.move", Move(id: id, to: place))
    }

    public func setStart(_ id: DownloadID, at time: Date?) async throws(EngineError) {
        struct Start: Encodable, Sendable {
            var id: DownloadID
            var start_at: UInt64?
        }
        try await command("download.start_at", Start(id: id, start_at: time?.unixSeconds))
    }

    public func relocate(_ id: DownloadID, filename: String?, directory: String?) async throws(EngineError) {
        struct Place: Encodable, Sendable {
            var id: DownloadID
            var filename: String?
            var directory: String?
        }
        let place = Place(id: id, filename: filename, directory: directory)
        let _: Nothing = try await callAlone("download.relocate", place, timeout: Self.fileTimeout)
    }

    public func renew(_ id: DownloadID, with link: String) async throws(EngineError) {
        struct Renewal: Encodable, Sendable {
            var id: DownloadID
            var url: String
        }
        let _: Nothing = try await callAlone(
            "download.renew", Renewal(id: id, url: link), timeout: Self.inspectionTimeout)
    }

    public func awaitLink(_ id: DownloadID, _ awaits: Bool) async throws(EngineError) {
        struct Waiting: Encodable, Sendable {
            var id: DownloadID
            var awaits: Bool
        }
        try await command("download.await_link", Waiting(id: id, awaits: awaits))
    }

    public func unpack(_ id: DownloadID) async throws(EngineError) {
        let _: Nothing = try await callAlone("download.unpack", Target(id: id), timeout: Self.fileTimeout)
    }

    public func readLinks(in text: String) async throws(EngineError) -> [FoundLink] {
        try await call(questions, "links.read", ["text": text])
    }

    public func links(onPage link: String) async throws(EngineError) -> PageLinks {
        try await callAlone("page.links", ["url": link], timeout: Self.inspectionTimeout)
    }

    public func inspectMedia(_ link: String) async throws(EngineError) -> MediaPreview {
        try await callAlone("media.inspect", ["url": link], timeout: Self.inspectionTimeout)
    }

    public func mediaTools() async throws(EngineError) -> MediaTools {
        try await call(questions, "media.tools", Nothing())
    }

    public func installMediaTools() async throws(EngineError) -> MediaTools {
        try await call(commands, "media.install_tools", Nothing())
    }

    public func removeMediaTools() async throws(EngineError) -> MediaTools {
        try await call(commands, "media.remove_tools", Nothing())
    }

    public func logins() async throws(EngineError) -> [Login] {
        try await call(questions, "logins.list", Nothing())
    }

    public func setLogin(host: String, username: String, password: String) async throws(EngineError) -> [Login] {
        try await call(commands, "logins.set", ["host": host, "username": username, "password": password])
    }

    public func removeLogin(host: String) async throws(EngineError) -> [Login] {
        try await call(commands, "logins.remove", ["host": host])
    }

    public func setWhenDone(_ action: WhenDone) async throws(EngineError) {
        try await command("engine.when_done", ["action": action])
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

    public func updateSettings(_ change: SettingsChange) async throws(EngineError) -> EngineSettings {
        try await call(commands, "settings.update", change)
    }

    /// What it answers also arrives as an event.
    private func command(_ method: String, _ params: some Encodable & Sendable) async throws(EngineError) {
        let _: Nothing = try await call(commands, method, params)
    }

    /// On a connection of its own, because it may take long and others should not wait for it.
    private func callAlone<Output: Decodable & Sendable>(
        _ method: String, _ params: some Encodable & Sendable, timeout: TimeInterval
    ) async throws(EngineError) -> Output {
        let queue = CallQueue(label: "engine-single", path: path, timeout: timeout)
        return try await call(queue, method, params)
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
    var priority: DownloadPriority?
    var files: [Int]?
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

    /// Nobody waits for the answer.
    func post(_ method: String, _ params: some Encodable & Sendable) {
        queue.async { let _: Result<Nothing, DaemonError> = self.attempt(method, params) }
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

    private func callOnce<Output: Decodable>(_ method: String, _ params: some Encodable) -> Result<Output, DaemonError>
    {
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
