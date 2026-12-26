import Foundation

public enum MediaFormat: String, Codable, Sendable, CaseIterable {
    /// The best picture and sound, in the kind of file that holds them.
    case best
    /// MP4 that also plays on televisions and old devices.
    case compatible
    /// Only the sound, as the site has it.
    case audio
    case mp3

    public var hasPicture: Bool { self == .best || self == .compatible }
}

/// Makes a page a video instead of a file.
public struct MediaRequest: Codable, Sendable, Equatable {
    public var format: MediaFormat
    /// Lines of the picture, such as 1080. The best of all if missing.
    public var maxHeight: Int?
    /// Languages, such as `en`.
    public var subtitles: [String]

    public init(format: MediaFormat = .best, maxHeight: Int? = nil, subtitles: [String] = []) {
        self.format = format
        self.maxHeight = maxHeight
        self.subtitles = subtitles
    }

    enum CodingKeys: String, CodingKey {
        case format, subtitles
        case maxHeight = "max_height"
    }
}

/// What a page offers, before anything is fetched.
public struct MediaPreview: Decodable, Sendable, Equatable {
    /// To add it with. Not always the address that was asked about.
    public var url: String
    public var title: String
    /// Who made it, or the channel. May be empty.
    public var author: String
    /// Such as "YouTube".
    public var site: String
    /// Seconds.
    public var duration: UInt64?
    public var isLive: Bool
    /// A picture in Base64.
    public var thumbnail: String?
    /// The best first, one for each height. Empty if there is only sound. A height of `0` is a video whose
    /// site does not tell it.
    public var qualities: [MediaQuality]
    public var audioSize: UInt64?
    public var subtitles: [Subtitle]
    /// Of a playlist or channel. The rest then describes the list.
    public var entries: [MediaEntry]

    public init(
        url: String, title: String, author: String = "", site: String = "", duration: UInt64? = nil,
        isLive: Bool = false, thumbnail: String? = nil, qualities: [MediaQuality] = [], audioSize: UInt64? = nil,
        subtitles: [Subtitle] = [], entries: [MediaEntry] = []
    ) {
        self.url = url
        self.title = title
        self.author = author
        self.site = site
        self.duration = duration
        self.isLive = isLive
        self.thumbnail = thumbnail
        self.qualities = qualities
        self.audioSize = audioSize
        self.subtitles = subtitles
        self.entries = entries
    }

    enum CodingKeys: String, CodingKey {
        case url, title, author, site, duration, thumbnail, qualities, subtitles, entries
        case isLive = "is_live"
        case audioSize = "audio_size"
    }
}

public struct MediaQuality: Decodable, Sendable, Equatable {
    public var height: Int
    /// Pictures per second.
    public var fps: Int
    public var isHDR: Bool
    /// Picture and sound together, often only estimated.
    public var size: UInt64?

    public init(height: Int, fps: Int = 30, isHDR: Bool = false, size: UInt64? = nil) {
        self.height = height
        self.fps = fps
        self.isHDR = isHDR
        self.size = size
    }

    enum CodingKeys: String, CodingKey {
        case height, fps, size
        case isHDR = "is_hdr"
    }

    /// "2160p60 HDR"
    var name: String { "\(height)p\(fps > 30 ? String(fps) : "")\(isHDR ? " HDR" : "")" }
}

public struct Subtitle: Decodable, Sendable, Equatable, Identifiable {
    /// For `MediaRequest.subtitles`.
    public var language: String
    public var name: String
    /// Written by a program.
    public var isAutomatic: Bool

    public init(language: String, name: String, isAutomatic: Bool = false) {
        self.language = language
        self.name = name
        self.isAutomatic = isAutomatic
    }

    public var id: String { language }
    public var title: String { name.isEmpty ? language : name }

    enum CodingKeys: String, CodingKey {
        case language, name
        case isAutomatic = "is_automatic"
    }
}

public struct MediaEntry: Decodable, Sendable, Equatable {
    public var url: String
    public var title: String
    public var duration: UInt64?

    public init(url: String, title: String, duration: UInt64? = nil) {
        self.url = url
        self.title = title
        self.duration = duration
    }
}

/// What was chosen for a download, once the page has been read.
public struct MediaDetails: Decodable, Sendable, Equatable {
    public var title: String
    public var author: String
    public var site: String
    public var duration: UInt64?
    /// Such as "1080p60 · VP9 · Opus".
    public var quality: String

    public init(
        title: String = "", author: String = "", site: String = "", duration: UInt64? = nil, quality: String = ""
    ) {
        self.title = title
        self.author = author
        self.site = site
        self.duration = duration
        self.quality = quality
    }
}

/// The programs that fetch videos.
public struct MediaTools: Decodable, Sendable, Equatable {
    public var isSupported: Bool
    /// All that is required is there.
    public var isReady: Bool
    public var tools: [MediaTool]
    /// What installing or updating would fetch, in bytes; `0` if everything is there and recent.
    public var downloadSize: UInt64
    /// From 0 to 1 while that is running.
    public var progress: Double?
    /// Why the last attempt failed.
    public var error: String?

    public init(
        isSupported: Bool = true, isReady: Bool = false, tools: [MediaTool] = [], downloadSize: UInt64 = 0,
        progress: Double? = nil, error: String? = nil
    ) {
        self.isSupported = isSupported
        self.isReady = isReady
        self.tools = tools
        self.downloadSize = downloadSize
        self.progress = progress
        self.error = error
    }

    enum CodingKeys: String, CodingKey {
        case tools, progress, error
        case isSupported = "is_supported"
        case isReady = "is_ready"
        case downloadSize = "download_size"
    }

    /// The engine deletes only what it has fetched itself.
    public var canBeRemoved: Bool { tools.contains { $0.origin == .own } }

    private var missing: [MediaTool] { tools.filter { $0.origin == .missing } }
    private var size: String { downloadSize > 0 ? " (\(Format.roundSize(downloadSize)))" : "" }

    /// "Videos need yt-dlp and FFmpeg. Both are free and come from their projects on GitHub (72 MB)."
    public var request: String {
        let names = Format.list(missing.map(\.name))
        return switch missing.count {
        case 0: "Videos need more programs. They are free and come from their projects on GitHub\(size)."
        case 1: "Videos need \(names). It is free and comes from its project on GitHub\(size)."
        case 2: "Videos need \(names). Both are free and come from their projects on GitHub\(size)."
        default: "Videos need \(names). All are free and come from their projects on GitHub\(size)."
        }
    }

    /// "FFmpeg is missing. Without it, many videos come in a low quality only", if videos work, but not as well
    /// as they could.
    public var improvement: String? {
        guard isReady, downloadSize > 0, let first = missing.first else { return nil }
        let names = "\(Format.list(missing.map(\.name))) \(missing.count == 1 ? "is" : "are") missing"
        return [names, first.note].compactMap(\.self).joined(separator: ". ")
    }

    /// What getting the rest means now. `nil` if everything is there and recent.
    public var installLabel: String? {
        guard downloadSize > 0 else { return nil }
        let verb = missing.isEmpty ? "Update" : missing.count == 1 ? "Get It" : "Get Them"
        return verb + size
    }
}

public struct MediaTool: Decodable, Sendable, Equatable, Identifiable {
    public enum Origin: String, Decodable, Sendable {
        case missing
        /// Installed by the user or the system.
        case system
        /// Fetched by the engine into its own folder.
        case own
        case bundled
    }

    /// Such as "yt-dlp".
    public var name: String
    /// What it is for, in a few words.
    public var purpose: String
    public var isRequired: Bool
    public var origin: Origin
    public var version: String?
    /// Such as "Too old for most sites".
    public var note: String?

    public init(
        name: String, purpose: String = "", isRequired: Bool = true, origin: Origin = .missing,
        version: String? = nil, note: String? = nil
    ) {
        self.name = name
        self.purpose = purpose
        self.isRequired = isRequired
        self.origin = origin
        self.version = version
        self.note = note
    }

    public var id: String { name }

    enum CodingKeys: String, CodingKey {
        case name, purpose, origin, version, note
        case isRequired = "is_required"
    }

    /// "2026.12.12", or why there is none.
    public var state: String {
        switch origin {
        case .missing: "Missing"
        case .system: [version, "from this computer"].compactMap(\.self).joined(separator: ", ")
        case .own, .bundled: version ?? "Installed"
        }
    }

    /// "Joins picture and sound"
    public var description: String {
        [purpose, note ?? ""].filter { !$0.isEmpty }.map(Format.sentence).joined(separator: ". ")
    }
}

/// How videos are fetched if nobody says it.
public struct MediaSettings: Codable, Sendable, Equatable {
    /// What a site can have, for choices that are made before anybody has asked it.
    public static let usualHeights = [2160, 1440, 1080, 720, 480, 360]

    public var format: MediaFormat
    public var maxHeight: Int?
    public var subtitles: [String]
    /// Keep the programs that the engine has fetched itself up to date.
    public var updatesTools: Bool

    public init(
        format: MediaFormat = .best, maxHeight: Int? = nil, subtitles: [String] = [], updatesTools: Bool = true
    ) {
        self.format = format
        self.maxHeight = maxHeight
        self.subtitles = subtitles
        self.updatesTools = updatesTools
    }

    enum CodingKeys: String, CodingKey {
        case format, subtitles
        case maxHeight = "max_height"
        case updatesTools = "update_tools"
    }

    public var request: MediaRequest { MediaRequest(format: format, maxHeight: maxHeight, subtitles: subtitles) }
}

/// One choice for picture and sound. The format for old devices is a switch of its own.
public enum VideoQuality: Hashable, Sendable {
    case best
    /// The best that has no more lines.
    case height(Int)
    case sound
    case mp3

    public init(_ request: MediaRequest) {
        self =
            switch (request.format, request.maxHeight) {
            case (.audio, _): .sound
            case (.mp3, _): .mp3
            case (_, let height?): .height(height)
            case (_, nil): .best
            }
    }

    public var hasPicture: Bool { self != .sound && self != .mp3 }

    func request(playsEverywhere: Bool, subtitles: [String]) -> MediaRequest {
        var request = MediaRequest(subtitles: hasPicture ? subtitles : [])
        switch self {
        case .best: break
        case .height(let height): request.maxHeight = height
        case .sound: request.format = .audio
        case .mp3: request.format = .mp3
        }
        if hasPicture, playsEverywhere { request.format = .compatible }
        return request
    }

    /// Without sizes, for settings and lists of videos.
    public var title: String {
        switch self {
        case .best: "Best"
        case .height(let height): "Up to \(height)p"
        case .sound: "Sound only"
        case .mp3: "Sound only as MP3"
        }
    }
}

extension MediaSettings {
    public var quality: VideoQuality {
        get { VideoQuality(request) }
        set {
            let new = newValue.request(playsEverywhere: playsEverywhere, subtitles: subtitles)
            (format, maxHeight) = (new.format, new.maxHeight)
        }
    }

    public var playsEverywhere: Bool {
        get { format == .compatible }
        set { if format.hasPicture { format = newValue ? .compatible : .best } }
    }

    /// Also one that another program has set.
    public var qualities: [VideoQuality] {
        let heights = Set(Self.usualHeights + [maxHeight].compactMap(\.self)).sorted(by: >)
        return [.best] + heights.map(VideoQuality.height) + [.sound, .mp3]
    }
}
