public struct EngineSettings: Codable, Sendable, Equatable {
    public static let connectionRange = 1...32
    public static let concurrentRange = 1...20
    public static let retryRange = 0...100

    public var downloadDirectory: String
    /// Per download.
    public var connections: Int
    public var maxConcurrent: Int
    /// Bytes per second for all downloads together; `0` means unlimited.
    public var speedLimit: UInt64
    /// Attempts without progress before a download fails.
    public var maxRetries: Int

    public init(
        downloadDirectory: String,
        connections: Int = 8,
        maxConcurrent: Int = 3,
        speedLimit: UInt64 = 0,
        maxRetries: Int = 8
    ) {
        self.downloadDirectory = downloadDirectory
        self.connections = connections
        self.maxConcurrent = maxConcurrent
        self.speedLimit = speedLimit
        self.maxRetries = maxRetries
    }

    enum CodingKeys: String, CodingKey {
        case downloadDirectory = "download_dir"
        case connections
        case maxConcurrent = "max_concurrent"
        case speedLimit = "speed_limit"
        case maxRetries = "max_retries"
    }
}

/// What is `nil` stays as it is.
public struct SettingsChange: Encodable, Sendable, Equatable {
    public var downloadDirectory: String?
    public var connections: Int?
    public var maxConcurrent: Int?
    public var speedLimit: UInt64?
    public var maxRetries: Int?

    public init(
        downloadDirectory: String? = nil,
        connections: Int? = nil,
        maxConcurrent: Int? = nil,
        speedLimit: UInt64? = nil,
        maxRetries: Int? = nil
    ) {
        self.downloadDirectory = downloadDirectory
        self.connections = connections
        self.maxConcurrent = maxConcurrent
        self.speedLimit = speedLimit
        self.maxRetries = maxRetries
    }

    public var isEmpty: Bool { self == SettingsChange() }

    enum CodingKeys: String, CodingKey {
        case downloadDirectory = "download_dir"
        case connections
        case maxConcurrent = "max_concurrent"
        case speedLimit = "speed_limit"
        case maxRetries = "max_retries"
    }
}
