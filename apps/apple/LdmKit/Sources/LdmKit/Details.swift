/// What a view of a single download shows. Asked for while it is on screen, about once a second.
public struct DownloadDetails: Decodable, Sendable, Equatable {
    /// How complete each stretch of the file is, in percent. Empty while the length is unknown.
    public var map: [UInt8]
    /// Bytes per second, one sample per second, the latest last.
    public var speedHistory: [UInt64]
    public var uploadHistory: [UInt64]
    public var connections: [Connection]
    public var sources: [Source]
    /// Over the time that the download was running.
    public var averageSpeed: UInt64
    public var peakSpeed: UInt64
    public var activeSeconds: UInt64
    /// Such as `sha256:9f86d0…`.
    public var checksum: String?
    public var torrent: TorrentDetails?
    public var media: MediaDetails?

    public init(
        map: [UInt8] = [], speedHistory: [UInt64] = [], uploadHistory: [UInt64] = [],
        connections: [Connection] = [], sources: [Source] = [], averageSpeed: UInt64 = 0, peakSpeed: UInt64 = 0,
        activeSeconds: UInt64 = 0, checksum: String? = nil, torrent: TorrentDetails? = nil,
        media: MediaDetails? = nil
    ) {
        self.map = map
        self.speedHistory = speedHistory
        self.uploadHistory = uploadHistory
        self.connections = connections
        self.sources = sources
        self.averageSpeed = averageSpeed
        self.peakSpeed = peakSpeed
        self.activeSeconds = activeSeconds
        self.checksum = checksum
        self.torrent = torrent
        self.media = media
    }

    enum CodingKeys: String, CodingKey {
        case map, connections, sources, checksum, torrent, media
        case speedHistory = "speed_history"
        case uploadHistory = "upload_history"
        case averageSpeed = "average_speed"
        case peakSpeed = "peak_speed"
        case activeSeconds = "active_seconds"
    }
}

/// A connection that is receiving a part of the file.
public struct Connection: Decodable, Sendable, Equatable {
    public var position: UInt64
    public var speed: UInt64

    public init(position: UInt64, speed: UInt64) {
        self.position = position
        self.speed = speed
    }
}

public struct Source: Decodable, Sendable, Equatable {
    public enum Role: String, Decodable, Sendable {
        /// The address that the user or the browser gave.
        case origin
        case mirror
        /// Passes on files of GitHub.
        case proxy
    }

    public enum State: String, Decodable, Sendable {
        case idle
        case active
        case slow
        case failed
    }

    public var host: String
    public var role: Role
    public var state: State
    public var connections: Int
    public var speed: UInt64
    public var downloaded: UInt64
    /// Why it is slow or has failed. Fit for the user.
    public var note: String?

    public init(
        host: String, role: Role = .origin, state: State = .idle, connections: Int = 0, speed: UInt64 = 0,
        downloaded: UInt64 = 0, note: String? = nil
    ) {
        self.host = host
        self.role = role
        self.state = state
        self.connections = connections
        self.speed = speed
        self.downloaded = downloaded
        self.note = note
    }
}

public struct TorrentDetails: Decodable, Sendable, Equatable {
    /// Hexadecimal.
    public var infoHash: String
    /// Empty until the peers have sent the list.
    public var files: [TorrentFile]
    /// Those with a connection, the fastest first, at most 100.
    public var peers: [Peer]
    public var knownPeers: Int
    public var trackers: [String]

    public init(
        infoHash: String = "", files: [TorrentFile] = [], peers: [Peer] = [], knownPeers: Int = 0,
        trackers: [String] = []
    ) {
        self.infoHash = infoHash
        self.files = files
        self.peers = peers
        self.knownPeers = knownPeers
        self.trackers = trackers
    }

    enum CodingKeys: String, CodingKey {
        case files, peers, trackers
        case infoHash = "info_hash"
        case knownPeers = "known_peers"
    }
}

public struct TorrentFile: Decodable, Sendable, Equatable {
    /// Counts from 0.
    public var index: Int
    /// Below the folder of the torrent, with `/` between the parts.
    public var path: String
    public var size: UInt64
    public var downloaded: UInt64
    public var selected: Bool

    public init(index: Int, path: String, size: UInt64, downloaded: UInt64 = 0, selected: Bool = true) {
        self.index = index
        self.path = path
        self.size = size
        self.downloaded = downloaded
        self.selected = selected
    }
}

public struct Peer: Decodable, Sendable, Equatable {
    public var address: String
    /// Such as "qBittorrent 5.1".
    public var client: String
    public var speed: UInt64
    public var uploadSpeed: UInt64
    /// From 0 to 1.
    public var progress: Double

    public init(address: String, client: String, speed: UInt64 = 0, uploadSpeed: UInt64 = 0, progress: Double = 0) {
        self.address = address
        self.client = client
        self.speed = speed
        self.uploadSpeed = uploadSpeed
        self.progress = progress
    }

    enum CodingKeys: String, CodingKey {
        case address, client, speed, progress
        case uploadSpeed = "upload_speed"
    }
}

/// What a torrent holds, before it is added.
public struct TorrentPreview: Decodable, Sendable, Equatable {
    public var name: String
    public var files: [TorrentFile]

    public init(name: String, files: [TorrentFile]) {
        self.name = name
        self.files = files
    }
}

/// All downloads together.
public struct Statistics: Decodable, Sendable, Equatable {
    public var speed: UInt64
    public var uploadSpeed: UInt64
    /// One sample per second, always up to now.
    public var speedHistory: [UInt64]
    public var uploadHistory: [UInt64]
    /// The last 31 days without hours in which nothing happened.
    public var hours: [Traffic]
    /// Since the first start.
    public var totalDownloaded: UInt64
    public var totalUploaded: UInt64
    public var totalFiles: UInt64
    /// On the drive of the download folder.
    public var freeSpace: UInt64?

    public init(
        speed: UInt64 = 0, uploadSpeed: UInt64 = 0, speedHistory: [UInt64] = [], uploadHistory: [UInt64] = [],
        hours: [Traffic] = [], totalDownloaded: UInt64 = 0, totalUploaded: UInt64 = 0, totalFiles: UInt64 = 0,
        freeSpace: UInt64? = nil
    ) {
        self.speed = speed
        self.uploadSpeed = uploadSpeed
        self.speedHistory = speedHistory
        self.uploadHistory = uploadHistory
        self.hours = hours
        self.totalDownloaded = totalDownloaded
        self.totalUploaded = totalUploaded
        self.totalFiles = totalFiles
        self.freeSpace = freeSpace
    }

    enum CodingKeys: String, CodingKey {
        case speed, hours
        case uploadSpeed = "upload_speed"
        case speedHistory = "speed_history"
        case uploadHistory = "upload_history"
        case totalDownloaded = "total_downloaded"
        case totalUploaded = "total_uploaded"
        case totalFiles = "total_files"
        case freeSpace = "free_space"
    }
}

public struct Traffic: Decodable, Sendable, Equatable {
    /// Unix seconds of the start of the hour.
    public var hour: UInt64
    public var downloaded: UInt64
    public var uploaded: UInt64
    /// Finished downloads.
    public var files: Int

    public init(hour: UInt64, downloaded: UInt64 = 0, uploaded: UInt64 = 0, files: Int = 0) {
        self.hour = hour
        self.downloaded = downloaded
        self.uploaded = uploaded
        self.files = files
    }
}
