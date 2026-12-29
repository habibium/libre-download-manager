import Foundation

/// Hours of the week in local time.
public struct TimeWindow: Codable, Sendable, Equatable {
    public static let minutesOfDay = 24 * 60
    static let everyDay: UInt8 = 0b111_1111

    public var isOn: Bool
    /// Bit 0 is Monday, bit 6 Sunday. A window over midnight belongs to the day on which it begins.
    public var days: UInt8
    /// Minutes since midnight. The same twice means the whole day.
    public var from: Int
    public var to: Int

    public init(isOn: Bool = false, days: UInt8 = 0b111_1111, from: Int = 60, to: Int = 7 * 60) {
        self.isOn = isOn
        self.days = days
        self.from = from
        self.to = to
    }

    enum CodingKeys: String, CodingKey {
        case days, from, to
        case isOn = "is_on"
    }

    /// `weekday` counts like the calendar: 1 is Sunday. The last day cannot be taken out, because a window
    /// without any would never open.
    public subscript(weekday weekday: Int) -> Bool {
        get { days & Self.bit(weekday) != 0 }
        set {
            let new = newValue ? days | Self.bit(weekday) : days & ~Self.bit(weekday)
            if new != 0 { days = new }
        }
    }

    private static func bit(_ weekday: Int) -> UInt8 { 1 << UInt8((weekday + 5) % 7) }

    /// In the order in which the user's calendar has them.
    public static func weekdays(_ calendar: Calendar = .current) -> [Int] {
        (0..<7).map { (calendar.firstWeekday - 1 + $0) % 7 + 1 }
    }

    /// For the pickers of the system, which know only dates.
    public static func date(ofMinute minute: Int, _ calendar: Calendar = .current) -> Date {
        // A day without a change of the clock, so that every time exists.
        let day = calendar.date(from: DateComponents(year: 2026, month: 1, day: 15)) ?? .distantPast
        return calendar.date(bySettingHour: minute / 60, minute: minute % 60, second: 0, of: day) ?? day
    }

    public static func minute(of date: Date, _ calendar: Calendar = .current) -> Int {
        calendar.component(.hour, from: date) * 60 + calendar.component(.minute, from: date)
    }

    public var fromDate: Date {
        get { Self.date(ofMinute: from) }
        set { from = Self.minute(of: newValue) }
    }
    public var toDate: Date {
        get { Self.date(ofMinute: to) }
        set { to = Self.minute(of: newValue) }
    }

    /// What the two times do not say by themselves.
    public var hint: String? {
        if from == to { return "The whole day" }
        return to < from ? "Ends on the next day" : nil
    }
}

/// Files of one kind.
public struct FileCategory: Codable, Sendable, Equatable, Identifiable {
    /// Stays the same when the name changes.
    public var id: String
    public var name: String
    /// Below the download folder, or anywhere if it is a full path.
    public var folder: String
    /// In lower case and without a dot. The first category that has one of a file gets it.
    public var extensions: [String]

    public init(id: String, name: String, folder: String, extensions: [String]) {
        self.id = id
        self.name = name
        self.folder = folder
        self.extensions = extensions
    }

    /// Those that a new engine has.
    public static let usual = [
        make("video", "Videos", "mp4 mkv webm mov avi m4v wmv flv ts m2ts mpg mpeg ogv 3gp"),
        make("music", "Music", "mp3 m4a flac ogg opus wav aac wma aiff aif mka m4b"),
        make("picture", "Pictures", "jpg jpeg png gif webp avif heic svg tif tiff bmp psd raw"),
        make(
            "document", "Documents",
            "pdf epub mobi azw3 djvu doc docx odt rtf txt md csv xls xlsx ods ppt pptx odp"),
        make(
            "program", "Programs", "exe msi msix dmg pkg deb rpm apk appimage flatpak flatpakref snap jar run"),
        make("archive", "Archives", "zip rar 7z tar gz tgz bz2 xz txz zst lz4 cab iso img"),
    ]

    private static func make(_ id: String, _ name: String, _ extensions: String) -> Self {
        Self(id: id, name: name, folder: name, extensions: extensions.split(separator: " ").map(String.init))
    }

    public var symbol: String { Self.symbol(of: id) }

    /// The same as those of the file types.
    public static func symbol(of id: String?) -> String {
        switch id {
        case "video": "film"
        case "music": "music.note"
        case "picture": "photo"
        case "document": "doc.text"
        case "program": "app"
        case "archive": "doc.zipper"
        default: "tag"
        }
    }

    /// "mp4, mkv, webm and 11 more"
    public var summary: String {
        let shown = 5
        let list = extensions.prefix(shown).joined(separator: ", ")
        let rest = extensions.count - shown
        return rest > 0 ? "\(list) and \(rest) more" : list
    }
}

public enum ProxyMode: String, Codable, Sendable, CaseIterable {
    case system
    case none
    case manual

    public var title: String {
        switch self {
        case .system: "Same as the system"
        case .none: "None"
        case .manual: "Manual"
        }
    }
}

public struct ProxySettings: Codable, Sendable, Equatable {
    /// Among `bypass`: the network around this device.
    public static let local = "<local>"

    public var mode: ProxyMode
    /// With a name and password if it wants them.
    public var url: String
    /// Reached directly: names, with those below them, or addresses.
    public var bypass: [String]

    public init(mode: ProxyMode = .system, url: String = "", bypass: [String] = [local]) {
        self.mode = mode
        self.url = url
        self.bypass = bypass
    }
}

/// A name for a site. The password stays in the engine.
public struct Login: Codable, Sendable, Equatable, Identifiable {
    public var host: String
    public var username: String

    public init(host: String, username: String) {
        self.host = host
        self.username = username
    }

    public var id: String { host }
}

/// What the computer does once nothing is left to do.
public enum WhenDone: String, Codable, Sendable, CaseIterable {
    case nothing
    case sleep
    case shutDown = "shut_down"

    public var title: String {
        switch self {
        case .nothing: "Do Nothing"
        case .sleep: "Sleep"
        case .shutDown: "Shut Down"
        }
    }

    fileprivate var sentence: String {
        switch self {
        case .nothing: "Nothing happens"
        case .sleep: "Goes to sleep"
        case .shutDown: "Shuts down"
        }
    }
}

/// What holds for all downloads right now.
public struct EngineStatus: Decodable, Sendable, Equatable {
    /// Outside of the hours for downloads: when the next ones begin.
    public var waitsUntil: Date?
    /// By the clock or by hand.
    public var isSlow: Bool
    public var whenDone: WhenDone
    /// Everything is done, and it happens at this time unless somebody takes it back.
    public var whenDoneAt: Date?

    public init(
        waitsUntil: Date? = nil, isSlow: Bool = false, whenDone: WhenDone = .nothing, whenDoneAt: Date? = nil
    ) {
        self.waitsUntil = waitsUntil
        self.isSlow = isSlow
        self.whenDone = whenDone
        self.whenDoneAt = whenDoneAt
    }

    enum CodingKeys: String, CodingKey {
        case waitsUntil = "waits_until"
        case isSlow = "is_slow"
        case whenDone = "when_done"
        case whenDoneAt = "when_done_at"
    }

    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        func date(_ key: CodingKeys) throws -> Date? {
            try values.decodeIfPresent(TimeInterval.self, forKey: key).map(Date.init(timeIntervalSince1970:))
        }
        self.init(
            waitsUntil: try date(.waitsUntil), isSlow: try values.decodeIfPresent(Bool.self, forKey: .isSlow) ?? false,
            whenDone: try values.decodeIfPresent(WhenDone.self, forKey: .whenDone) ?? .nothing,
            whenDoneAt: try date(.whenDoneAt))
    }
}

/// Tells why nothing runs, why it is slow, or what happens at the end.
public enum PlanBanner: Sendable, Equatable, Identifiable {
    case countdown(WhenDone, Date)
    case afterwards(WhenDone)
    case waiting(until: Date)
    case slow(limit: UInt64, canTurnOff: Bool)

    /// What matters most comes first.
    static func all(
        _ status: EngineStatus, _ settings: EngineSettings?, hasWaiting: Bool, isBusy: Bool
    ) -> [PlanBanner] {
        var banners: [PlanBanner] = []
        if status.whenDone != .nothing {
            if let date = status.whenDoneAt {
                banners.append(.countdown(status.whenDone, date))
            } else if hasWaiting || isBusy {
                banners.append(.afterwards(status.whenDone))
            }
        }
        if hasWaiting, let date = status.waitsUntil { banners.append(.waiting(until: date)) }
        if status.isSlow, isBusy, let settings {
            banners.append(.slow(limit: settings.slowLimit, canTurnOff: settings.slowNow))
        }
        return banners
    }

    public var id: String {
        switch self {
        case .countdown: "countdown"
        case .afterwards: "afterwards"
        case .waiting: "waiting"
        case .slow: "slow"
        }
    }

    public func text(at now: Date = .now) -> String {
        switch self {
        case .countdown(let action, let date):
            let seconds = Int(date.timeIntervalSince(now).rounded(.up))
            return seconds > 0
                ? "\(action.sentence) in \(Format.count(seconds, "second", "seconds"))" : "\(action.sentence) now"
        case .afterwards(let action): return "\(action.sentence) when everything is done"
        case .waiting(let date): return "Downloads wait until \(Format.moment(date, now: now))"
        case .slow(let limit, _): return "Slow mode: \(Format.speed(limit)) at most"
        }
    }

    public var symbol: String {
        switch self {
        case .countdown(let action, _), .afterwards(let action): action == .sleep ? "moon.zzz" : "power"
        case .waiting: "clock"
        case .slow: "tortoise"
        }
    }
}

public enum QueueMove: String, Codable, Sendable, CaseIterable {
    case earlier
    case later
    case first
    case last

    public var title: String {
        switch self {
        case .earlier: "Move Up"
        case .later: "Move Down"
        case .first: "To the Top"
        case .last: "To the End"
        }
    }

    public var symbol: String {
        switch self {
        case .earlier: "arrow.up"
        case .later: "arrow.down"
        case .first: "arrow.up.to.line"
        case .last: "arrow.down.to.line"
        }
    }
}

public enum LinkKind: String, Codable, Sendable {
    case file
    case torrent
    /// A page of a site with videos.
    case media
    /// Probably a web page and not a file.
    case page
}

/// Found in a text or on a page. Judged by its address alone.
public struct FoundLink: Decodable, Sendable, Equatable {
    public var url: String
    public var kind: LinkKind
    /// As far as the address tells.
    public var filename: String?
    /// `FileCategory.id`
    public var category: String?
    /// What the page shows for it. May be empty.
    public var label: String

    public init(url: String, kind: LinkKind, filename: String? = nil, category: String? = nil, label: String = "") {
        self.url = url
        self.kind = kind
        self.filename = filename
        self.category = category
        self.label = label
    }

    /// The best name there is for people.
    public var title: String {
        if let filename, !filename.isEmpty { return filename }
        if kind == .torrent, let name = Links.torrentName(url) { return name }
        return label.isEmpty ? Links.withoutPassword(url) : label
    }
}

/// Everything that a web page leads to.
public struct PageLinks: Decodable, Sendable, Equatable {
    public var title: String
    /// In the order of the page, each once.
    public var links: [FoundLink]

    public init(title: String, links: [FoundLink]) {
        self.title = title
        self.links = links
    }
}
