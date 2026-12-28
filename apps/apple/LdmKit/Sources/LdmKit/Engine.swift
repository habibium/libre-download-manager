import Foundation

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
    /// The page on which the link was.
    public var referrer: String?
    /// Look for a video or sound on the page at `url`.
    public var media: MediaRequest?
    /// Name of a folder below the download folder, for what belongs together.
    public var folder: String?
    /// Not before this time.
    public var startAt: Date?
    /// As the settings say if missing.
    public var unpack: Bool?
    /// Fails with `EngineError.Kind.known` if it is in the list already.
    public var refusesKnown = false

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
        case url, directory, filename, connections, priority, checksum, mirrors, torrent, files, referrer, media
        case folder, unpack
        case speedLimit = "speed_limit"
        case startPaused = "start_paused"
        case startAt = "start_at"
        case ifKnown = "if_known"
    }

    public func encode(to encoder: any Encoder) throws {
        var values = encoder.container(keyedBy: CodingKeys.self)
        try values.encode(url, forKey: .url)
        try values.encodeIfPresent(directory, forKey: .directory)
        try values.encodeIfPresent(filename, forKey: .filename)
        try values.encodeIfPresent(connections, forKey: .connections)
        try values.encode(speedLimit, forKey: .speedLimit)
        try values.encode(startPaused, forKey: .startPaused)
        try values.encode(priority, forKey: .priority)
        try values.encodeIfPresent(checksum, forKey: .checksum)
        try values.encode(mirrors, forKey: .mirrors)
        try values.encodeIfPresent(torrent, forKey: .torrent)
        try values.encodeIfPresent(files, forKey: .files)
        try values.encodeIfPresent(referrer, forKey: .referrer)
        try values.encodeIfPresent(media, forKey: .media)
        try values.encodeIfPresent(folder, forKey: .folder)
        try values.encodeIfPresent(startAt?.unixSeconds, forKey: .startAt)
        try values.encodeIfPresent(unpack, forKey: .unpack)
        try values.encode(refusesKnown ? "refuse" : "add", forKey: .ifKnown)
    }
}

extension Date {
    /// As the engine counts time.
    public var unixSeconds: UInt64 { UInt64(max(timeIntervalSince1970, 0)) }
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
    var abilities: Abilities { get }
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

    /// Changes the place among the waiting downloads of the same priority.
    func move(_ id: DownloadID, to place: QueueMove) async throws(EngineError)
    /// As soon as possible without a time.
    func setStart(_ id: DownloadID, at time: Date?) async throws(EngineError)
    /// Renames or moves the file, finished or not. What is `nil` stays as it is.
    func relocate(_ id: DownloadID, filename: String?, directory: String?) async throws(EngineError)
    /// Goes on from a new address, if it leads to the same file.
    func renew(_ id: DownloadID, with link: String) async throws(EngineError)
    /// Lets the next matching download from the browser renew this one.
    func awaitLink(_ id: DownloadID, _ awaits: Bool) async throws(EngineError)
    /// Unpacks a finished archive into a folder next to it.
    func unpack(_ id: DownloadID) async throws(EngineError)

    /// Finds the links in a text and makes many of one with a pattern such as `[001-120]`. Asks nobody.
    func readLinks(in text: String) async throws(EngineError) -> [FoundLink]
    /// Everything that a web page leads to.
    func links(onPage link: String) async throws(EngineError) -> PageLinks

    /// Takes several seconds.
    func inspectMedia(_ link: String) async throws(EngineError) -> MediaPreview
    func mediaTools() async throws(EngineError) -> MediaTools
    /// Answers at once; `mediaTools` tells how far it is.
    func installMediaTools() async throws(EngineError) -> MediaTools
    func removeMediaTools() async throws(EngineError) -> MediaTools

    func logins() async throws(EngineError) -> [Login]
    func setLogin(host: String, username: String, password: String) async throws(EngineError) -> [Login]
    func removeLogin(host: String) async throws(EngineError) -> [Login]

    /// What the computer does once, when all downloads are done.
    func setWhenDone(_ action: WhenDone) async throws(EngineError)
}

/// What not every system allows. Views leave out what does not work.
public struct Abilities: Sendable, Equatable {
    /// Files can go into any folder, on any drive.
    public var choosesFolders: Bool
    /// Needs programs that the engine starts.
    public var fetchesVideos: Bool
    /// The browser hands over downloads, so it can also give an old one a new link.
    public var hearsFromBrowser: Bool

    /// The page of the settings that helps can be opened from anywhere.
    public var opensSettings: Bool

    public static let computer = Abilities(
        choosesFolders: true, fetchesVideos: true, hearsFromBrowser: true, opensSettings: true)
    public static let phone = Abilities(
        choosesFolders: false, fetchesVideos: false, hearsFromBrowser: false, opensSettings: false)
}

/// For engines on phones.
extension Engine {
    public var abilities: Abilities { .phone }
    public func awaitLink(_ id: DownloadID, _ awaits: Bool) async throws(EngineError) { throw .isNotSupported }
    public func inspectMedia(_ link: String) async throws(EngineError) -> MediaPreview { throw .isNotSupported }
    public func mediaTools() async throws(EngineError) -> MediaTools { throw .isNotSupported }
    public func installMediaTools() async throws(EngineError) -> MediaTools { throw .isNotSupported }
    public func removeMediaTools() async throws(EngineError) -> MediaTools { throw .isNotSupported }
    public func setWhenDone(_ action: WhenDone) async throws(EngineError) { throw .isNotSupported }
}

/// The message is a sentence for the user.
public struct EngineError: Error, Equatable {
    /// As far as it decides what to do next.
    public enum Kind: Sendable, Equatable {
        case other
        /// In the list already, under this id.
        case known(DownloadID?)
        /// Programs for videos are missing.
        case needsTools
        case noMedia
        case needsLogin
    }

    public var message: String
    public var kind: Kind

    public init(_ message: String, _ kind: Kind = .other) {
        self.message = message
        self.kind = kind
    }

    var isKnown: Bool { if case .known = kind { true } else { false } }

    /// For an engine from before the app.
    public static let isNotSupported = EngineError("The download engine cannot do that yet")
}

public enum EngineMessage: Sendable, Equatable {
    /// Replaces everything received before. Downloads come oldest first.
    case snapshot([Download], EngineSettings, EngineStatus = EngineStatus())
    case added(Download)
    case updated(Download)
    case removed(DownloadID)
    case settings(EngineSettings)
    case status(EngineStatus)
    /// Trying again without being asked; the text is for the user.
    case lost(String)
    /// Stopped on purpose, for example by `ldm stop`. Only the user starts it again.
    case stopped
}
