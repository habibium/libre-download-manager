import Foundation

public typealias DownloadID = UInt64

public enum DownloadState: String, Codable, Sendable, CaseIterable {
    case queued
    case connecting
    case downloading
    /// Every connection failed; waiting before trying again.
    case retrying
    case paused
    case completed
    case failed
    /// Stopped by the user and partial data deleted. Resuming starts from zero.
    case cancelled

    public var isActive: Bool {
        switch self {
        case .connecting, .downloading, .retrying: true
        default: false
        }
    }

    public var isFinished: Bool {
        switch self {
        case .completed, .failed, .cancelled: true
        default: false
        }
    }

    public var canPause: Bool { isActive || self == .queued }

    public var canResume: Bool {
        switch self {
        case .paused, .failed, .cancelled: true
        default: false
        }
    }

    public var canCancel: Bool {
        switch self {
        case .completed, .cancelled: false
        default: true
        }
    }
}

public struct Download: Sendable, Equatable, Identifiable {
    public var id: DownloadID
    public var url: String
    /// May change until the server has answered.
    public var filename: String
    public var directory: String
    public var state: DownloadState
    /// Missing when the server did not announce a length.
    public var total: UInt64?
    public var downloaded: UInt64
    /// Missing until the server has answered once.
    public var resumable: Bool?
    /// Bytes per second; `0` means unlimited.
    public var speedLimit: UInt64
    public var text: DisplayText

    public init(
        id: DownloadID,
        url: String,
        filename: String,
        directory: String,
        state: DownloadState,
        total: UInt64? = nil,
        downloaded: UInt64 = 0,
        resumable: Bool? = nil,
        speedLimit: UInt64 = 0,
        text: DisplayText = DisplayText()
    ) {
        self.id = id
        self.url = url
        self.filename = filename
        self.directory = directory
        self.state = state
        self.total = total
        self.downloaded = downloaded
        self.resumable = resumable
        self.speedLimit = speedLimit
        self.text = text
    }

    public var file: URL {
        URL(filePath: directory, directoryHint: .isDirectory).appending(path: filename, directoryHint: .notDirectory)
    }

    /// From 0 to 1, or `nil` when the length is unknown.
    public var fraction: Double? {
        switch total {
        case 0?: 1
        case let total?: min(Double(downloaded) / Double(total), 1)
        case nil: state == .completed ? 1 : nil
        }
    }

    /// A failed download counts as finished, but retrying it continues where it stopped.
    public var hasPartialData: Bool { state == .failed && downloaded > 0 }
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
    /// What matters in the current state, joined with " · "
    public var summary: String

    public init(status: String = "", size: String = "", speed: String = "", eta: String = "", summary: String = "") {
        self.status = status
        self.size = size
        self.speed = speed
        self.eta = eta
        self.summary = summary
    }
}

extension Download: Decodable {
    enum CodingKeys: String, CodingKey {
        case id, url, filename, directory, state, total, downloaded, resumable, text
        case speedLimit = "speed_limit"
    }
}
