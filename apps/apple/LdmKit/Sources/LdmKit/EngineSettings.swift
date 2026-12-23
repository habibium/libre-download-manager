public struct EngineSettings: Codable, Sendable, Equatable {
    public static let connectionRange = 1...32
    public static let concurrentRange = 1...20
    public static let retryRange = 0...100
    public static let seedRatioRange = 0...10_000
    public static let portRange = 0...65_535
    public static let mostProxies = 16
    public static let usualProxies = ["https://gh-proxy.com", "https://gh-proxy.org", "https://ghfast.top"]

    public var downloadDirectory: String
    /// Per download.
    public var connections: Int
    public var maxConcurrent: Int
    /// Bytes per second for all downloads together; `0` means unlimited.
    public var speedLimit: UInt64
    /// Attempts without progress before a download fails.
    public var maxRetries: Int
    public var usesMirrors: Bool
    /// Pass on public files of GitHub.
    public var githubProxies: [String]
    /// Bytes per second that torrents may send; `0` means unlimited.
    public var uploadLimit: UInt64
    /// When a complete torrent stops being sent, in percent of its size; `0` is at once.
    public var seedRatio: Int
    /// For incoming torrent connections; `0` picks one.
    public var torrentPort: Int
    public var usesUPnP: Bool

    public init(
        downloadDirectory: String,
        connections: Int = 8,
        maxConcurrent: Int = 3,
        speedLimit: UInt64 = 0,
        maxRetries: Int = 8,
        usesMirrors: Bool = true,
        githubProxies: [String] = usualProxies,
        uploadLimit: UInt64 = 0,
        seedRatio: Int = 100,
        torrentPort: Int = 0,
        usesUPnP: Bool = false
    ) {
        self.downloadDirectory = downloadDirectory
        self.connections = connections
        self.maxConcurrent = maxConcurrent
        self.speedLimit = speedLimit
        self.maxRetries = maxRetries
        self.usesMirrors = usesMirrors
        self.githubProxies = githubProxies
        self.uploadLimit = uploadLimit
        self.seedRatio = seedRatio
        self.torrentPort = torrentPort
        self.usesUPnP = usesUPnP
    }

    typealias CodingKeys = SettingsKey
}

/// What is `nil` stays as it is.
public struct SettingsChange: Encodable, Sendable, Equatable {
    public var downloadDirectory: String?
    public var connections: Int?
    public var maxConcurrent: Int?
    public var speedLimit: UInt64?
    public var maxRetries: Int?
    public var usesMirrors: Bool?
    public var githubProxies: [String]?
    public var uploadLimit: UInt64?
    public var seedRatio: Int?
    public var torrentPort: Int?
    public var usesUPnP: Bool?

    public init(
        downloadDirectory: String? = nil,
        connections: Int? = nil,
        maxConcurrent: Int? = nil,
        speedLimit: UInt64? = nil,
        maxRetries: Int? = nil,
        usesMirrors: Bool? = nil,
        githubProxies: [String]? = nil,
        uploadLimit: UInt64? = nil,
        seedRatio: Int? = nil,
        torrentPort: Int? = nil,
        usesUPnP: Bool? = nil
    ) {
        self.downloadDirectory = downloadDirectory
        self.connections = connections
        self.maxConcurrent = maxConcurrent
        self.speedLimit = speedLimit
        self.maxRetries = maxRetries
        self.usesMirrors = usesMirrors
        self.githubProxies = githubProxies
        self.uploadLimit = uploadLimit
        self.seedRatio = seedRatio
        self.torrentPort = torrentPort
        self.usesUPnP = usesUPnP
    }

    public var isEmpty: Bool { self == SettingsChange() }

    typealias CodingKeys = SettingsKey
}

enum SettingsKey: String, CodingKey {
    case downloadDirectory = "download_dir"
    case connections
    case maxConcurrent = "max_concurrent"
    case speedLimit = "speed_limit"
    case maxRetries = "max_retries"
    case usesMirrors = "use_mirrors"
    case githubProxies = "github_proxies"
    case uploadLimit = "upload_limit"
    case seedRatio = "seed_ratio"
    case torrentPort = "torrent_port"
    case usesUPnP = "torrent_upnp"
}
