public struct EngineSettings: Codable, Sendable, Equatable {
    public static let connectionRange = 1...32
    public static let concurrentRange = 1...20
    public static let retryRange = 0...100
    public static let seedRatioRange = 0...10_000
    public static let portRange = 0...65_535
    public static let mostProxies = 16
    public static let mostTrackerLists = 16
    public static let mostCategories = 50
    public static let usualProxies = ["https://gh-proxy.com", "https://gh-proxy.org", "https://ghfast.top"]
    public static let usualTrackerLists = [
        "https://raw.githubusercontent.com/ngosang/trackerslist/master/trackers_best.txt"
    ]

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
    /// Also ask the trackers in `trackerLists` about public torrents.
    public var usesMoreTrackers = false
    /// Addresses of lists with one tracker per line.
    public var trackerLists = usualTrackerLists
    public var proxy = ProxySettings()
    public var categories = FileCategory.usual
    /// Unless a request names another folder.
    public var sortsIntoFolders = false
    public var unpacks = false
    public var deletesUnpacked = false
    /// Outside of these, downloads wait.
    public var downloadHours = TimeWindow()
    /// In these, `slowLimit` takes the place of `speedLimit`.
    public var slowHours = TimeWindow(from: 9 * 60, to: 17 * 60)
    /// The same right now, whatever the hour.
    public var slowNow = false
    public var slowLimit: UInt64 = 1_000_000
    public var media = MediaSettings()
    // Computers only.
    public var keepsAwake = true
    public var startsAtLogin = false
    /// Program to start after each download, followed by its arguments. `{file}` in them stands for the file.
    public var runAfter: [String] = []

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
    public var usesMoreTrackers: Bool?
    public var trackerLists: [String]?
    public var proxy: ProxySettings?
    public var categories: [FileCategory]?
    public var sortsIntoFolders: Bool?
    public var unpacks: Bool?
    public var deletesUnpacked: Bool?
    public var downloadHours: TimeWindow?
    public var slowHours: TimeWindow?
    public var slowNow: Bool?
    public var slowLimit: UInt64?
    public var media: MediaSettings?
    public var keepsAwake: Bool?
    public var startsAtLogin: Bool?
    public var runAfter: [String]?

    public init(_ edit: (inout SettingsChange) -> Void = { _ in }) {
        edit(&self)
    }

    /// What somebody has changed in `old`.
    init(from old: EngineSettings, to new: EngineSettings) {
        func pick<Value: Equatable>(_ value: KeyPath<EngineSettings, Value>) -> Value? {
            old[keyPath: value] == new[keyPath: value] ? nil : new[keyPath: value]
        }
        downloadDirectory = pick(\.downloadDirectory)
        connections = pick(\.connections)
        maxConcurrent = pick(\.maxConcurrent)
        speedLimit = pick(\.speedLimit)
        maxRetries = pick(\.maxRetries)
        usesMirrors = pick(\.usesMirrors)
        githubProxies = pick(\.githubProxies)
        uploadLimit = pick(\.uploadLimit)
        seedRatio = pick(\.seedRatio)
        torrentPort = pick(\.torrentPort)
        usesUPnP = pick(\.usesUPnP)
        usesMoreTrackers = pick(\.usesMoreTrackers)
        trackerLists = pick(\.trackerLists)
        proxy = pick(\.proxy)
        categories = pick(\.categories)
        sortsIntoFolders = pick(\.sortsIntoFolders)
        unpacks = pick(\.unpacks)
        deletesUnpacked = pick(\.deletesUnpacked)
        downloadHours = pick(\.downloadHours)
        slowHours = pick(\.slowHours)
        slowNow = pick(\.slowNow)
        slowLimit = pick(\.slowLimit)
        media = pick(\.media)
        keepsAwake = pick(\.keepsAwake)
        startsAtLogin = pick(\.startsAtLogin)
        runAfter = pick(\.runAfter)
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
    case usesMoreTrackers = "extra_trackers"
    case trackerLists = "tracker_lists"
    case proxy
    case categories
    case sortsIntoFolders = "sort_into_folders"
    case unpacks = "unpack"
    case deletesUnpacked = "delete_unpacked"
    case downloadHours = "download_hours"
    case slowHours = "slow_hours"
    case slowNow = "slow_now"
    case slowLimit = "slow_limit"
    case media
    case keepsAwake = "keep_awake"
    case startsAtLogin = "start_at_login"
    case runAfter = "run_after"
}
