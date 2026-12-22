public struct AddRequest: Encodable, Sendable, Equatable {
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

    public init(
        url: String,
        directory: String? = nil,
        filename: String? = nil,
        connections: Int? = nil,
        speedLimit: UInt64 = 0,
        startPaused: Bool = false
    ) {
        self.url = url
        self.directory = directory
        self.filename = filename
        self.connections = connections
        self.speedLimit = speedLimit
        self.startPaused = startPaused
    }

    enum CodingKeys: String, CodingKey {
        case url, directory, filename, connections
        case speedLimit = "speed_limit"
        case startPaused = "start_paused"
    }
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
    /// Bytes per second; `0` means unlimited.
    func setSpeedLimit(_ id: DownloadID, to limit: UInt64) async throws(EngineError)
    func pauseAll() async throws(EngineError)
    func resumeAll() async throws(EngineError)
    /// Drops completed, failed and cancelled entries; finished files stay.
    func clearFinished() async throws(EngineError)
    func updateSettings(_ change: SettingsChange) async throws(EngineError) -> EngineSettings
}

/// The message is a sentence for the user.
public struct EngineError: Error, Equatable {
    public var message: String

    public init(_ message: String) {
        self.message = message
    }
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
