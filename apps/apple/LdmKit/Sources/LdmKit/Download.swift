import Foundation

public typealias DownloadID = UInt64

public enum DownloadKind: String, Codable, Sendable {
    case http
    case torrent
    /// A video or sound from a web page.
    case media
}

/// Higher ones start first, may take the place of a lower one, and get most of a limited speed.
public enum DownloadPriority: String, Codable, Sendable, CaseIterable {
    case high
    case normal
    case low

    public var title: String {
        switch self {
        case .high: "High"
        case .normal: "Normal"
        case .low: "Low"
        }
    }

    public var higher: Self { self == .low ? .normal : .high }
    public var lower: Self { self == .high ? .normal : .low }
}

public enum DownloadState: String, Codable, Sendable, CaseIterable {
    case queued
    case connecting
    case downloading
    /// Every connection failed; waiting before trying again.
    case retrying
    /// Everything has arrived and is being compared with a checksum, or a torrent looks at what is
    /// already there.
    case checking
    /// Everything has arrived; picture and sound are being joined, or an archive unpacked.
    case processing
    case paused
    /// A complete torrent that is still sent to others.
    case seeding
    case completed
    case failed
    /// Stopped by the user and partial data deleted. Resuming starts from zero.
    case cancelled

    public var isActive: Bool {
        switch self {
        case .connecting, .downloading, .retrying, .checking, .processing: true
        default: false
        }
    }

    public var isFinished: Bool {
        switch self {
        case .completed, .failed, .cancelled: true
        default: false
        }
    }

    /// The complete file is at its place.
    public var hasFile: Bool { self == .completed || self == .seeding }

    public var canPause: Bool { isActive || self == .queued || self == .seeding }

    public var canResume: Bool {
        switch self {
        case .paused, .failed, .cancelled: true
        default: false
        }
    }

    public var canCancel: Bool {
        switch self {
        case .completed, .seeding, .cancelled: false
        default: true
        }
    }
}

public struct Download: Sendable, Equatable, Identifiable {
    public var id: DownloadID
    /// Empty for a torrent that came as a file.
    public var url: String
    /// May change until the server has answered.
    public var filename: String
    public var directory: String
    public var state: DownloadState
    /// Missing when the server did not announce a length.
    public var total: UInt64?
    public var downloaded: UInt64
    /// Bytes per second.
    public var speed: UInt64
    public var connections: Int
    /// Missing until the server has answered once.
    public var resumable: Bool?
    /// Bytes per second; `0` means unlimited.
    public var speedLimit: UInt64
    /// Written for the middle of a sentence.
    public var error: String?
    public var createdAt: Date
    public var finishedAt: Date?
    public var kind: DownloadKind
    public var priority: DownloadPriority
    /// Torrents only.
    public var uploadSpeed: UInt64
    /// The file matched a published checksum, or that of its torrent.
    public var isVerified: Bool
    public var text: DisplayText
    /// `FileCategory.id`
    public var category: String?
    /// Waiting, but not to start before this time.
    public var startAt: Date?
    /// On which the link was.
    public var page: String?
    /// Failed because the address does not work any more.
    public var needsNewLink = false
    /// The next matching download from the browser gives it a new address.
    public var awaitsLink = false
    /// The finished file is a web page, although the address did not look like one.
    public var isPage = false
    /// Folder with the content of the finished archive.
    public var unpacked: String?

    public init(
        id: DownloadID,
        url: String,
        filename: String,
        directory: String,
        state: DownloadState,
        total: UInt64? = nil,
        downloaded: UInt64 = 0,
        speed: UInt64 = 0,
        connections: Int = 0,
        resumable: Bool? = nil,
        speedLimit: UInt64 = 0,
        error: String? = nil,
        createdAt: Date = Date(timeIntervalSince1970: 0),
        finishedAt: Date? = nil,
        kind: DownloadKind = .http,
        priority: DownloadPriority = .normal,
        uploadSpeed: UInt64 = 0,
        isVerified: Bool = false,
        text: DisplayText = DisplayText()
    ) {
        self.id = id
        self.url = url
        self.filename = filename
        self.directory = directory
        self.state = state
        self.total = total
        self.downloaded = downloaded
        self.speed = speed
        self.connections = connections
        self.resumable = resumable
        self.speedLimit = speedLimit
        self.error = error
        self.createdAt = createdAt
        self.finishedAt = finishedAt
        self.kind = kind
        self.priority = priority
        self.uploadSpeed = uploadSpeed
        self.isVerified = isVerified
        self.text = text
    }

    public var file: URL {
        URL(filePath: directory, directoryHint: .isDirectory).appending(path: filename, directoryHint: .inferFromPath)
    }

    /// From 0 to 1, or `nil` when the length is unknown.
    public var fraction: Double? {
        switch total {
        case 0?: 1
        case let total?: min(Double(downloaded) / Double(total), 1)
        case nil: state.hasFile ? 1 : nil
        }
    }

    /// A bar makes sense only on the way.
    public var progress: Double? { state.isFinished || state.hasFile ? nil : fraction }

    /// A failed download counts as finished, but retrying it continues where it stopped.
    public var hasPartialData: Bool { state == .failed && downloaded > 0 }

    /// Whether `other` differs only in numbers that change all the time, not in what can be done with it or
    /// where it belongs in the list.
    func isSame(exceptProgress other: Download) -> Bool {
        state == other.state && filename == other.filename && directory == other.directory && url == other.url
            && kind == other.kind && priority == other.priority && category == other.category
            && startAt == other.startAt && needsNewLink == other.needsNewLink && awaitsLink == other.awaitsLink
            && isPage == other.isPage && unpacked == other.unpacked && error == other.error
            && speedLimit == other.speedLimit
    }

    private static let archives: Set = [
        "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "tzst",
    ]

    /// Finished archives that nobody has unpacked yet. Not images of disks, which are opened as they are.
    public var canBeUnpacked: Bool {
        state == .completed && unpacked == nil && kind != .torrent && !isPage
            && Self.archives.contains((filename as NSString).pathExtension.lowercased())
    }

    /// What is still to be written.
    public var missing: UInt64? { total.map { $0 - min(downloaded, $0) } }
}

/// Ready to show, so that no app needs rules of its own for sizes and durations.
public struct DisplayText: Codable, Sendable, Equatable {
    /// "Paused", "Failed: the server answered 404 Not Found"
    public var status: String
    /// "12.4 MB of 80.1 MB"
    public var size: String
    /// "3.2 MB/s", empty when not transferring
    public var speed: String
    /// "2 min 10 s left", empty when unknown
    public var eta: String
    /// "120 kB/s", empty when nothing is sent
    public var upload: String
    /// What matters in the current state, joined with " · "
    public var summary: String

    public init(
        status: String = "", size: String = "", speed: String = "", eta: String = "", upload: String = "",
        summary: String = ""
    ) {
        self.status = status
        self.size = size
        self.speed = speed
        self.eta = eta
        self.upload = upload
        self.summary = summary
    }

    /// The engine writes for terminals, too, where every space is the same.
    public init(engineStatus: String, size: String, speed: String, eta: String, upload: String, summary: String) {
        self.init(
            status: Format.unbreakable(engineStatus), size: Format.unbreakable(size), speed: Format.unbreakable(speed),
            eta: Format.unbreakable(eta), upload: Format.unbreakable(upload), summary: Format.unbreakable(summary))
    }

    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        func text(_ key: CodingKeys) throws -> String { try values.decodeIfPresent(String.self, forKey: key) ?? "" }
        self.init(
            engineStatus: try text(.status), size: try text(.size), speed: try text(.speed), eta: try text(.eta),
            upload: try text(.upload), summary: try text(.summary))
    }
}

extension Download: Decodable {
    enum CodingKeys: String, CodingKey {
        case id, url, filename, directory, state, total, downloaded, speed, connections, resumable, error, kind
        case priority, text, category, page, unpacked
        case speedLimit = "speed_limit"
        case createdAt = "created_at"
        case finishedAt = "finished_at"
        case uploadSpeed = "upload_speed"
        case isVerified = "verified"
        case startAt = "start_at"
        case needsNewLink = "needs_new_link"
        case awaitsLink = "awaits_link"
        case isPage = "is_page"
    }

    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        func date(_ key: CodingKeys) throws -> Date? {
            try values.decodeIfPresent(TimeInterval.self, forKey: key).map(Date.init(timeIntervalSince1970:))
        }
        self.init(
            id: try values.decode(DownloadID.self, forKey: .id),
            url: try values.decode(String.self, forKey: .url),
            filename: try values.decode(String.self, forKey: .filename),
            directory: try values.decode(String.self, forKey: .directory),
            state: try values.decode(DownloadState.self, forKey: .state),
            total: try values.decodeIfPresent(UInt64.self, forKey: .total),
            downloaded: try values.decode(UInt64.self, forKey: .downloaded),
            speed: try values.decode(UInt64.self, forKey: .speed),
            connections: try values.decode(Int.self, forKey: .connections),
            resumable: try values.decodeIfPresent(Bool.self, forKey: .resumable),
            speedLimit: try values.decode(UInt64.self, forKey: .speedLimit),
            error: try values.decodeIfPresent(String.self, forKey: .error),
            createdAt: try date(.createdAt) ?? Date(timeIntervalSince1970: 0),
            finishedAt: try date(.finishedAt),
            kind: try values.decodeIfPresent(DownloadKind.self, forKey: .kind) ?? .http,
            priority: try values.decodeIfPresent(DownloadPriority.self, forKey: .priority) ?? .normal,
            uploadSpeed: try values.decodeIfPresent(UInt64.self, forKey: .uploadSpeed) ?? 0,
            isVerified: try values.decodeIfPresent(Bool.self, forKey: .isVerified) ?? false,
            text: try values.decode(DisplayText.self, forKey: .text))
        func flag(_ key: CodingKeys) throws -> Bool { try values.decodeIfPresent(Bool.self, forKey: key) ?? false }
        category = try values.decodeIfPresent(String.self, forKey: .category)
        startAt = try date(.startAt)
        page = try values.decodeIfPresent(String.self, forKey: .page)
        needsNewLink = try flag(.needsNewLink)
        awaitsLink = try flag(.awaitsLink)
        isPage = try flag(.isPage)
        unpacked = try values.decodeIfPresent(String.self, forKey: .unpacked)
    }
}
