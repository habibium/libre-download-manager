public struct AddRequest: Encodable, Sendable, Equatable {
    /// A web or magnet link. May be empty if there is a `torrent`.
    public var url: String
    /// The folder from the settings if missing.
    public var directory: String?
    /// A suggestion. The engine makes it safe and never overwrites files.
    public var filename: String?
    /// The number from the settings if missing.
    public var connections: Int?
    /// Bytes per second; `0` means unlimited.
    public var speedLimit: UInt64
    public var startPaused: Bool
    public var priority: DownloadPriority
    /// Such as `sha256:9f86d0…`.
    public var checksum: String?
    /// Other addresses of the same file.
    public var mirrors: [String]
    /// Content of a torrent file in Base64.
    public var torrent: String?
    /// Which files of a torrent to fetch, by index. All if missing.
    public var files: [Int]?

    public init(
        url: String,
        directory: String? = nil,
        filename: String? = nil,
        connections: Int? = nil,
        speedLimit: UInt64 = 0,
        startPaused: Bool = false,
        priority: DownloadPriority = .normal,
        checksum: String? = nil,
        mirrors: [String] = [],
        torrent: String? = nil,
        files: [Int]? = nil
    ) {
        self.url = url
        self.directory = directory
        self.filename = filename
        self.connections = connections
        self.speedLimit = speedLimit
        self.startPaused = startPaused
        self.priority = priority
        self.checksum = checksum
        self.mirrors = mirrors
        self.torrent = torrent
        self.files = files
    }

    enum CodingKeys: String, CodingKey {
        case url, directory, filename, connections, priority, checksum, mirrors, torrent, files
        case speedLimit = "speed_limit"
        case startPaused = "start_paused"
    }
}

/// Where a torrent comes from.
public enum TorrentSource: Sendable, Hashable {
    /// A magnet link, or the address of a torrent file.
    case link(String)
    /// Content of a torrent file in Base64.
    case file(String)
}

/// The engine as the apps see it: in the background on the Mac, inside the app on a phone.
///
/// Whatever these calls change also arrives as an `EngineMessage`.
public protocol Engine: Sendable {
    /// Returns the id of the new download.
    func add(_ request: AddRequest) async throws(EngineError) -> DownloadID
    func pause(_ id: DownloadID) async throws(EngineError)
    /// Continues a paused, retries a failed, restarts a cancelled download.
    func resume(_ id: DownloadID) async throws(EngineError)
    /// Deletes the partial data but keeps the entry.
    func cancel(_ id: DownloadID) async throws(EngineError)
    /// Partial data is always deleted, a finished file only with `deleteFile`.
    func remove(_ id: DownloadID, deleteFile: Bool) async throws(EngineError)
    /// The same without waiting for the engine, so that it also works while the app ends.
    func post(removing id: DownloadID, deleteFile: Bool)
    /// Bytes per second; `0` means unlimited.
    func setSpeedLimit(_ id: DownloadID, to limit: UInt64) async throws(EngineError)
    func setPriority(_ id: DownloadID, to priority: DownloadPriority) async throws(EngineError)
    /// Changes which files of a torrent are fetched, by index.
    func selectFiles(_ id: DownloadID, _ files: [Int]) async throws(EngineError)
    func pauseAll() async throws(EngineError)
    func resumeAll() async throws(EngineError)
    func updateSettings(_ change: SettingsChange) async throws(EngineError) -> EngineSettings
    func details(of id: DownloadID) async throws(EngineError) -> DownloadDetails
    func statistics() async throws(EngineError) -> Statistics
    /// Lists the files of a torrent without adding it. Takes a while for magnet links, whose list
    /// comes from other people.
    func inspect(_ torrent: TorrentSource) async throws(EngineError) -> TorrentPreview
}

/// The message is a sentence for the user.
public struct EngineError: Error, Equatable {
    public var message: String

    public init(_ message: String) {
        self.message = message
    }

    /// For an engine from before the app.
    public static let isNotSupported = EngineError("The download engine cannot do that yet")
}

public enum EngineMessage: Sendable, Equatable {
    /// Replaces everything received before. Downloads come oldest first.
    case snapshot([Download], EngineSettings)
    case added(Download)
    case updated(Download)
    case removed(DownloadID)
    case settings(EngineSettings)
    /// Trying again without being asked; the text is for the user.
    case lost(String)
    /// Stopped on purpose, for example by `ldm stop`. Only the user starts it again.
    case stopped
}
