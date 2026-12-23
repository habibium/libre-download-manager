import Dispatch
import Foundation
import LDMEngine
import LdmKit

/// Where the engine keeps things inside the app's own folder.
public struct AppFolders: Sendable {
    /// The system moves this folder with every update of the app.
    public let home: URL
    /// Visible in the Files app.
    public let documents: URL
    public let state: URL
    /// Pieces that the system has fetched and the engine has not taken yet.
    public let pieces: URL

    public init(home: URL = URL(filePath: NSHomeDirectory(), directoryHint: .isDirectory)) {
        self.home = home
        documents = home.appending(path: "Documents", directoryHint: .isDirectory)
        let own = home.appending(
            path: "Library/Application Support/libre-download-manager", directoryHint: .isDirectory)
        state = own.appending(path: "state", directoryHint: .isDirectory)
        pieces = own.appending(path: "pieces", directoryHint: .isDirectory)
    }

    /// The folder that the user means by `name`, always inside the documents. `nil` for none.
    public func directory(named name: String) -> String? {
        let parts = name.split(separator: "/").map { $0.trimmingCharacters(in: .whitespaces) }
        let safe = parts.filter { !$0.isEmpty && $0 != "." && $0 != ".." }
        return safe.isEmpty ? nil : safe.reduce(documents) { $0.appending(path: $1) }.path
    }
}

/// The engine inside the app.
public final class EmbeddedEngine: LdmKit.Engine {
    /// A phone is often without a connection, which must not end a download.
    static let retries: UInt32 = 50

    private let opener: Opener
    private let listener = Listener()

    public init(folders: AppFolders = AppFolders()) {
        opener = Opener(folders: folders, listener: listener)
    }

    /// Loads the saved downloads and continues what was running. Call again after `.lost`.
    public func start(_ receive: @escaping @MainActor @Sendable (EngineMessage) -> Void) async {
        listener.receive = receive
        do {
            _ = try await opener.engine()
        } catch {
            listener.send(.lost(Self.describe(error).message))
        }
    }

    public func add(_ request: LdmKit.AddRequest) async throws(LdmKit.EngineError) -> DownloadID {
        try await run { engine in
            try await engine.add(
                request: LDMEngine.AddRequest(
                    url: request.url, directory: request.directory, filename: request.filename,
                    connections: request.connections.map { UInt32($0) }, speedLimit: request.speedLimit,
                    startPaused: request.startPaused, priority: .init(request.priority), checksum: request.checksum,
                    mirrors: request.mirrors, torrent: request.torrent, files: request.files?.map { UInt32($0) })
            ).id
        }
    }

    public func pause(_ id: DownloadID) async throws(LdmKit.EngineError) {
        try await run { engine in _ = try await engine.pause(id: id) }
    }

    public func resume(_ id: DownloadID) async throws(LdmKit.EngineError) {
        try await run { engine in _ = try await engine.resume(id: id) }
    }

    public func cancel(_ id: DownloadID) async throws(LdmKit.EngineError) {
        try await run { engine in _ = try await engine.cancel(id: id) }
    }

    public func remove(_ id: DownloadID, deleteFile: Bool) async throws(LdmKit.EngineError) {
        try await run { engine in try await engine.remove(id: id, deleteFile: deleteFile) }
    }

    /// Undoing is over when the app leaves the screen, which gives this enough time.
    public func post(removing id: DownloadID, deleteFile: Bool) {
        Task { try? await remove(id, deleteFile: deleteFile) }
    }

    public func setPriority(_ id: DownloadID, to priority: DownloadPriority) async throws(LdmKit.EngineError) {
        try await run { engine in _ = try await engine.setPriority(id: id, priority: .init(priority)) }
    }

    public func selectFiles(_ id: DownloadID, _ files: [Int]) async throws(LdmKit.EngineError) {
        try await run { engine in _ = try await engine.selectFiles(id: id, files: files.map { UInt32($0) }) }
    }

    public func details(of id: DownloadID) async throws(LdmKit.EngineError) -> LdmKit.DownloadDetails {
        try await run { engine in .init(try engine.details(id: id)) }
    }

    public func statistics() async throws(LdmKit.EngineError) -> Statistics {
        try await run { engine in .init(await engine.stats()) }
    }

    public func inspect(_ torrent: TorrentSource) async throws(LdmKit.EngineError) -> LdmKit.TorrentPreview {
        try await run { engine in
            switch torrent {
            case .link(let link): .init(try await engine.inspectTorrent(url: link, torrent: nil))
            case .file(let content): .init(try await engine.inspectTorrent(url: nil, torrent: content))
            }
        }
    }

    public func setSpeedLimit(_ id: DownloadID, to limit: UInt64) async throws(LdmKit.EngineError) {
        try await run { engine in _ = try await engine.setSpeedLimit(id: id, bytesPerSecond: limit) }
    }

    public func pauseAll() async throws(LdmKit.EngineError) {
        try await run { engine in try await engine.pauseAll() }
    }

    public func resumeAll() async throws(LdmKit.EngineError) {
        try await run { engine in try await engine.resumeAll() }
    }

    public func updateSettings(_ change: LdmKit.SettingsChange) async throws(LdmKit.EngineError) -> EngineSettings {
        try await run { engine in
            EngineSettings(
                try await engine.updateSettings(
                    change: LDMEngine.SettingsChange(
                        downloadDir: change.downloadDirectory, connections: change.connections.map { UInt32($0) },
                        maxConcurrent: change.maxConcurrent.map { UInt32($0) }, speedLimit: change.speedLimit,
                        maxRetries: change.maxRetries.map { UInt32($0) }, useMirrors: change.usesMirrors,
                        githubProxies: change.githubProxies, uploadLimit: change.uploadLimit,
                        seedRatio: change.seedRatio.map { UInt32($0) }, torrentPort: change.torrentPort.map { UInt16($0) },
                        torrentUpnp: change.usesUPnP)))
        }
    }

    /// Saves all progress. The engine cannot be used afterwards.
    func shutDown() async {
        try? await opener.engine().shutdown()
    }

    private func run<Output: Sendable>(
        _ call: @Sendable (LDMEngine.Engine) async throws -> Output
    ) async throws(LdmKit.EngineError) -> Output {
        do {
            return try await call(opener.engine())
        } catch {
            throw Self.describe(error)
        }
    }

    private static func describe(_ error: any Error) -> LdmKit.EngineError {
        switch error {
        case let error as LdmKit.EngineError: error
        case LDMEngine.EngineError.NotFound(let reason), LDMEngine.EngineError.Invalid(let reason),
            LDMEngine.EngineError.Rejected(let reason), LDMEngine.EngineError.WrongState(let reason),
            LDMEngine.EngineError.Io(let reason):
            LdmKit.EngineError(reason.prefix(1).uppercased() + reason.dropFirst())
        default:
            LdmKit.EngineError(error.localizedDescription)
        }
    }
}

extension EmbeddedEngine: HandOverEngine {
    public func downloads() async -> [LdmKit.Download] {
        guard let engine = try? await opener.engine() else { return [] }
        return engine.list().map(LdmKit.Download.init)
    }

    public func handOver(pieceSize: UInt64) async -> [PieceOrder] {
        guard let engine = try? await opener.engine() else { return [] }
        return await engine.handOver(pieceSize: pieceSize).flatMap { order in
            let headers = order.headers.map { PieceOrder.header($0.name, $0.value) }
            return order.pieces.map { piece in
                PieceOrder(
                    download: order.id, url: order.url, headers: headers + [("Range", piece.range)],
                    length: piece.end - piece.start)
            }
        }
    }

    public func takeBack(_ piece: FinishedPiece) async throws(LdmKit.EngineError) {
        try await run { engine in
            let headers = piece.headers.map { Header(name: $0.key, value: $0.value) }
            _ = try await engine.takeBack(
                id: piece.download,
                piece: FetchedPiece(status: UInt16(piece.status), headers: headers, file: piece.file.path))
        }
    }

    public func endHandOver() async {
        try? await opener.engine().endHandOver()
    }

    public func hold() async {
        try? await opener.engine().hold()
    }

    public func release() async {
        try? await opener.engine().release()
    }
}

/// Opens the engine once, away from the main thread because it blocks for a moment.
private actor Opener {
    private let folders: AppFolders
    private let listener: Listener
    private var opening: Task<LDMEngine.Engine, any Error>?

    init(folders: AppFolders, listener: Listener) {
        self.folders = folders
        self.listener = listener
    }

    func engine() async throws -> LDMEngine.Engine {
        let task = opening ?? Task.detached { [folders, listener] in try await Self.open(folders, listener) }
        opening = task
        do {
            return try await task.value
        } catch {
            if opening == task { opening = nil }
            throw error
        }
    }

    private static func open(_ folders: AppFolders, _ listener: Listener) async throws -> LDMEngine.Engine {
        let isNew = !FileManager.default.fileExists(atPath: folders.state.path)
        try FileManager.default.createDirectory(at: folders.state, withIntermediateDirectories: true)
        excludeFromBackup(folders.state)
        let engine = try LDMEngine.Engine.open(
            config: Config(
                stateDir: folders.state.path, defaultDownloadDir: folders.documents.path, home: folders.home.path),
            listener: listener)
        if isNew {
            _ = try await engine.updateSettings(change: LDMEngine.SettingsChange(maxRetries: EmbeddedEngine.retries))
        }
        return engine
    }
}

private final class Listener: EngineListener, @unchecked Sendable {
    private let lock = NSLock()
    /// Downloads whose files are already kept out of backups. Only touched in `onEvent`.
    private var excluded: Set<UInt64> = []
    private var receiver: (@MainActor @Sendable (EngineMessage) -> Void)?

    var receive: (@MainActor @Sendable (EngineMessage) -> Void)? {
        get { lock.withLock { receiver } }
        set { lock.withLock { receiver = newValue } }
    }

    func onEvent(event: EngineEvent) {
        switch event {
        case .snapshot(let downloads, let settings):
            send(.snapshot(downloads.map(LdmKit.Download.init), EngineSettings(settings)))
        case .added(let download): send(.added(LdmKit.Download(download)))
        case .updated(let download):
            keepOutOfBackup(download)
            send(.updated(LdmKit.Download(download)))
        case .removed(let id): send(.removed(id))
        case .settingsChanged(let settings): send(.settings(EngineSettings(settings)))
        }
    }

    /// The mark stays when the partial file gets its final name.
    private func keepOutOfBackup(_ download: LDMEngine.Download) {
        guard download.state == .downloading, excluded.insert(download.id).inserted else { return }
        excludeFromBackup(URL(filePath: download.path + ".part"))
    }

    /// The main queue keeps the order.
    func send(_ message: EngineMessage) {
        guard let receive else { return }
        DispatchQueue.main.async { MainActor.assumeIsolated { receive(message) } }
    }
}

/// Downloads can be fetched again, so they do not belong into the user's iCloud backup.
func excludeFromBackup(_ url: URL) {
    #if canImport(Darwin)
        var url = url
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? url.setResourceValues(values)
    #endif
}
