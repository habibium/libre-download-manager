import Foundation
import Observation

/// What the add dialog holds and does.
@MainActor
@Observable
public final class AddForm: Identifiable {
    /// Turns typing into one question to the engine.
    static let settlingTime = Duration.milliseconds(300)

    /// One link per line. A link with a pattern stands for many.
    public var text = "" {
        didSet {
            guard text != oldValue else { return }
            error = nil
            follow()
        }
    }
    /// What the text stands for, at first only guessed line by line.
    public private(set) var links: [FoundLink] = []
    /// The same once the engine has read it, so that a view of it stands still while somebody types.
    public private(set) var settledLinks: [FoundLink] = []
    /// Lines of text in which there is no link.
    public private(set) var unreadableLines = 0
    public private(set) var torrents: [TorrentDraft] = []
    /// Of a single link.
    public private(set) var video: VideoDraft?
    /// `nil` leaves the choice to the settings.
    public var directory: String?
    public var priority = DownloadPriority.normal
    // The following fit only a single file.
    public var filename = ""
    public var checksum = ""
    public var mirrors = ""
    public var connections: Int
    public var limit = SpeedLimitField()
    public var startsPaused = false
    public var startsLater = false
    public var startTime = StartTime.suggestion()
    public var unpacks: Bool
    public private(set) var error: String?
    /// The error is about one of the options that may be folded away.
    public private(set) var hasWrongOption = false
    public private(set) var isBusy = false
    public let adder = Adder()

    public let defaults: EngineSettings
    @ObservationIgnored private let engine: any Engine
    @ObservationIgnored private var isRead = true
    @ObservationIgnored private var reading: Task<Void, Never>?
    /// The page on which the user wants to look for a video, although it does not look like one that has any.
    @ObservationIgnored private var page: String?

    public init(engine: any Engine, settings: EngineSettings, offer: Offer = Offer()) {
        self.engine = engine
        defaults = settings
        connections = settings.connections
        unpacks = settings.unpacks
        add(offer)
    }

    // MARK: What there is to add

    private var count: Int { links.count + torrents.count { $0.isFile } }
    private var single: FoundLink? { count == 1 ? links.first : nil }
    private var fetchesVideos: Bool { engine.abilities.fetchesVideos }
    private func isVideo(_ link: FoundLink) -> Bool {
        guard let video, video.link == link.url else { return fetchesVideos && link.kind == .media }
        return video.preview != nil || link.kind == .media && !video.hasNone
    }

    /// Checksum and mirrors cannot fit several files, and a torrent or video has none.
    public var isSingleFile: Bool {
        count <= 1 && torrents.isEmpty && !links.contains { $0.kind == .torrent || isVideo($0) }
    }
    public var takesName: Bool { isSingleFile || video != nil && video?.isList == false }
    public var takesConnections: Bool { links.isEmpty || !links.allSatisfy(isVideo) }
    public var canUnpack: Bool { torrents.isEmpty && takesConnections }
    public var canSubmit: Bool {
        !isBusy && count > 0 && !torrents.contains(where: \.hasNothingChosen) && video?.canBeAdded != false
    }

    public var shownDirectory: String { directory ?? defaults.downloadDirectory }
    /// What the folder alone does not say.
    public var folderHint: String? {
        if let preview = video?.preview, video?.isList == true, !preview.title.isEmpty {
            return "Into a folder named “\(preview.title)”"
        }
        guard directory == nil, defaults.sortsIntoFolders else { return nil }
        let category = single.flatMap { link in defaults.categories.first { $0.id == link.category } }
        return category.map { "Into “\($0.folder)”" } ?? "Into the folders of the categories"
    }

    /// "120 links", and how many are something special. `nil` for a single one.
    public var linkSummary: String? {
        guard settledLinks.count > 1 else { return nil }
        let videos = settledLinks.count { $0.kind == .media }
        let torrents = settledLinks.count { $0.kind == .torrent }
        var parts = [Format.count(settledLinks.count, "link", "links")]
        if videos > 0, fetchesVideos { parts.append("\(videos) to \(videos == 1 ? "a video" : "videos")") }
        if torrents > 0 { parts.append("\(torrents) to \(torrents == 1 ? "a torrent" : "torrents")") }
        return parts.joined(separator: ", ")
    }

    /// Something to know about the links, before they are added.
    public var linkHint: String? {
        if !settledLinks.isEmpty, unreadableLines > 0 {
            return unreadableLines == 1
                ? "One line has no link and is left out" : "\(unreadableLines) lines have no link and are left out"
        }
        let pages = settledLinks.contains { $0.kind == .media }
        if pages, !fetchesVideos {
            return "Pages with videos are saved as they are. Fetching the videos needs a computer"
        }
        if pages, settledLinks.count > 1 { return "Videos come as the settings say: \(defaults.media.quality.title)" }
        return nil
    }

    /// "SHA-256", or what is wrong with it.
    public var checksumHint: (text: String, isValid: Bool)? {
        do throws(EngineError) {
            return try Checksum.read(checksum).map { ($0.kind, true) }
        } catch {
            return (error.message, false)
        }
    }

    // MARK: Changing it

    /// Adds to what is already there.
    public func add(_ offer: Offer) {
        if offer.areVideos == true, offer.links.count == 1 { page = offer.links[0] }
        let text = Links.unique(Links.lines(of: text) + offer.links).joined(separator: "\n")
        if text != self.text { self.text = text }
        for file in offer.torrents where !torrents.contains(where: { $0.source == .file(file.base64) }) {
            add(TorrentDraft(source: .file(file.base64), name: file.name))
        }
    }

    public func add(files: [URL]) {
        do throws(EngineError) {
            add(try Offer(urls: files))
        } catch {
            complain(error.message)
        }
    }

    public func complain(_ error: String) {
        self.error = error
    }

    public func remove(_ torrent: TorrentDraft) {
        torrents.removeAll { $0 === torrent }
        if case .link(let link) = torrent.source {
            text = Links.lines(of: text).filter { $0 != link }.joined(separator: "\n")
        }
    }

    private func add(_ torrent: TorrentDraft) {
        torrents.append(torrent)
        Task { await torrent.inspect(with: engine) }
    }

    // MARK: Reading the text

    /// Guesses first, so that nothing waits, and asks the engine once the text stands still.
    private func follow() {
        reading?.cancel()
        let known = Dictionary(settledLinks.map { ($0.url, $0) }) { first, _ in first }
        links = Links.lines(of: text).map { known[$0] ?? Links.guess($0) }
        isRead = links.isEmpty
        if links.isEmpty { (settledLinks, unreadableLines) = ([], 0) }
        dropDrafts()
        if isRead { return }
        reading = Task {
            try? await Task.sleep(for: Self.settlingTime)
            if !Task.isCancelled { await read() }
        }
    }

    private func read() async {
        let text = text
        let answer = (try? await engine.readLinks(in: text)) ?? []
        guard text == self.text else { return }
        // What the engine cannot read it is given as it is, because it explains why it refuses that.
        if !answer.isEmpty { links = answer }
        unreadableLines = answer.isEmpty ? 0 : Links.lines(of: text).count { Links.find(in: $0).isEmpty }
        settledLinks = links
        isRead = true
        dropDrafts()
        for link in links where link.kind == .torrent && !torrents.contains(where: { $0.source == .link(link.url) }) {
            add(TorrentDraft(source: .link(link.url), name: Links.torrentName(link.url) ?? "Magnet link"))
        }
        if let single, single.kind == .media || single.url == page { look(at: single) }
    }

    /// Drafts of links come and go with their lines.
    private func dropDrafts() {
        let wanted = links.filter { $0.kind == .torrent }.map(\.url)
        torrents.removeAll { if case .link(let link) = $0.source { !wanted.contains(link) } else { false } }
        if let video, video.link != single?.url { self.video = nil }
    }

    // MARK: Videos

    /// A single web page may hold one, but nobody looks without being asked.
    public var canLookForVideo: Bool {
        fetchesVideos && video == nil && settledLinks.count == 1 && single?.kind == .page
    }

    public func lookForVideo() {
        guard let single else { return }
        page = single.url
        look(at: single)
    }

    private func look(at link: FoundLink) {
        guard fetchesVideos, video?.link != link.url else { return }
        let draft = VideoDraft(link: link.url, engine: engine, settings: defaults.media)
        video = draft
        draft.startLooking()
    }

    // MARK: Adding

    /// What is not added yet stays out.
    public func abandon() {
        reading?.cancel()
        adder.abandon()
    }

    /// Returns whether everything was added, and the new downloads, the newest last. What failed
    /// stays in the form, with the reason in `error`. Without a dialog on screen, nobody can be asked.
    public func submit(asks: Bool = true) async -> (isDone: Bool, added: [DownloadID]) {
        guard canSubmit else { return (false, []) }
        isBusy = true
        defer { isBusy = false }
        error = nil
        hasWrongOption = false
        if !isRead {
            reading?.cancel()
            await read()
        }
        if let video, video.progress == .looking {
            await video.settled()
            // It may be a list, or nothing at all, which nobody knew when they decided.
            if video.progress != .ready || video.isList {
                if !asks, video.isList { error = "There are several videos on this page. Choose the ones that you want" }
                return (false, [])
            }
        }
        let items: [Adder.Item]
        do throws(EngineError) {
            items = try self.items(with: options())
        } catch {
            self.error = error.message
            hasWrongOption = true
            return (false, [])
        }
        let outcome = await adder.add(items, with: engine, asks: asks)
        let failures = outcome.failures
        torrents.removeAll { torrent in
            torrent.isFile && !failures.contains { $0.item.file === torrent }
        }
        if failures.isEmpty { return (true, outcome.added) }
        if failures.count < items.count {
            text = failures.filter { $0.item.file == nil }.map(\.item.request.url).joined(separator: "\n")
        }
        error = Adder.describe(failures.map { ($0.item.name, $0.reason) }, of: items.count)
        return (false, outcome.added)
    }

    /// For all of them. Throws what is wrong with one.
    private func options() throws(EngineError) -> AddRequest {
        guard let speedLimit = limit.value else { throw EngineError(SpeedLimitField.complaint) }
        var options = AddRequest(
            url: "", directory: directory, connections: connections == defaults.connections ? nil : connections,
            speedLimit: speedLimit, startPaused: startsPaused && !startsLater, priority: priority)
        if startsLater, startTime > .now { options.startAt = startTime }
        if canUnpack, unpacks != defaults.unpacks { options.unpack = unpacks }
        let name = filename.trimmingCharacters(in: .whitespaces)
        if takesName { options.filename = name.isEmpty ? nil : name }
        guard isSingleFile else { return options }
        do throws(EngineError) {
            options.checksum = try Checksum.read(checksum)?.value
        } catch {
            throw EngineError("The checksum is not complete: \(error.message)")
        }
        options.mirrors = mirrors.split { $0.isWhitespace }.map(String.init)
        if let wrong = options.mirrors.first(where: { !Links.isWebLink($0) }) {
            throw EngineError("“\(wrong)” is not a web link, so it cannot be a mirror")
        }
        return options
    }

    private func items(with options: AddRequest) -> [Adder.Item] {
        let ofLinks = links.flatMap { link in
            if let video, video.link == link.url, isVideo(link) { return video.items(options) }
            var request = options
            request.url = link.url
            if isVideo(link) { request.media = defaults.media.request }
            let torrent = torrents.first { $0.source == .link(link.url) }
            return [Adder.Item(name: link.title, request: torrent?.request(options) ?? request)]
        }
        return ofLinks
            + torrents.filter(\.isFile).map { Adder.Item(name: $0.name, request: $0.request(options), file: $0) }
    }
}

extension TorrentDraft {
    public var isFile: Bool { if case .file = source { true } else { false } }
}

/// When to start something later.
public enum StartTime {
    /// One in the morning, when most people need neither their computer nor their connection.
    public static func suggestion(now: Date = .now, _ calendar: Calendar = .current) -> Date {
        calendar.nextDate(after: now, matching: DateComponents(hour: 1, minute: 0), matchingPolicy: .nextTime)
            ?? now.addingTimeInterval(3600)
    }
}

/// A switch and a text field that together set a speed limit.
public struct SpeedLimitField: Sendable, Equatable {
    public static let complaint = "Enter a speed such as “500 kB/s” or “2 MB/s”"

    public var isOn: Bool
    public var text: String
    /// What a number without a unit is measured by.
    private var known: UInt64

    /// `0` means unlimited.
    public init(_ limit: UInt64 = 0) {
        isOn = limit > 0
        known = limit > 0 ? limit : SpeedText.suggestion
        text = SpeedText.format(known)
    }

    /// Bytes per second, `0` for unlimited, or `nil` if the text makes no sense.
    public var value: UInt64? {
        isOn ? SpeedText.parse(text, current: known) : 0
    }

    /// Writes the understood speed back, or the last one that was.
    public mutating func tidy() {
        known = SpeedText.parse(text, current: known) ?? known
        text = SpeedText.format(known)
    }
}
