import Foundation
import Observation

/// What the add dialog holds and does.
@MainActor
@Observable
public final class AddForm: Identifiable {
    /// Turns typing into one question to the engine.
    static let settlingTime = Duration.milliseconds(300)

    /// One link per line.
    public var text = "" {
        didSet {
            guard text != oldValue else { return }
            error = nil
            followLinks()
        }
    }
    public private(set) var torrents: [TorrentDraft] = []
    /// `nil` leaves the choice to the settings.
    public var directory: String?
    public var priority = DownloadPriority.normal
    // The following fit only a single web link.
    public var filename = ""
    public var checksum = ""
    public var mirrors = ""
    public var connections: Int
    public var limit = SpeedLimitField()
    public var startsPaused = false
    public private(set) var error: String?
    /// The error is about one of the options that may be folded away.
    public private(set) var hasWrongOption = false
    public private(set) var isBusy = false

    public let defaults: EngineSettings
    @ObservationIgnored private let engine: any Engine
    @ObservationIgnored private var isAbandoned = false
    @ObservationIgnored private var looking: Task<Void, Never>?

    public init(engine: any Engine, settings: EngineSettings, offer: Offer = Offer()) {
        self.engine = engine
        defaults = settings
        connections = settings.connections
        add(offer)
    }

    public var links: [String] { Links.lines(of: text) }
    private var count: Int { links.count + torrents.count { $0.isFile } }
    /// Name, checksum and mirrors cannot fit several files, and a torrent brings its own.
    public var isSingleFile: Bool { count <= 1 && torrents.isEmpty && !links.contains { Links.isTorrent($0) } }
    public var canSubmit: Bool { !isBusy && count > 0 && !torrents.contains(where: \.hasNothingChosen) }
    public var shownDirectory: String { directory ?? defaults.downloadDirectory }

    /// "SHA-256", or what is wrong with it.
    public var checksumHint: (text: String, isValid: Bool)? {
        do throws(EngineError) {
            return try Checksum.read(checksum).map { ($0.kind, true) }
        } catch {
            return (error.message, false)
        }
    }

    /// Adds to what is already there.
    public func add(_ offer: Offer) {
        let links = Links.unique(links + offer.links).joined(separator: "\n")
        if links != text { text = links }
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
        if case .link(let link) = torrent.source { text = links.filter { $0 != link }.joined(separator: "\n") }
    }

    private func add(_ torrent: TorrentDraft) {
        torrents.append(torrent)
        Task { await torrent.inspect(with: engine) }
    }

    /// Links to torrents come and go with their lines.
    private func followLinks() {
        let wanted = links.filter { Links.isTorrent($0) }
        torrents.removeAll { if case .link(let link) = $0.source { !wanted.contains(link) } else { false } }
        looking?.cancel()
        let new = wanted.filter { link in !torrents.contains { $0.source == .link(link) } }
        if new.isEmpty { return }
        looking = Task {
            try? await Task.sleep(for: Self.settlingTime)
            if Task.isCancelled { return }
            for link in new { add(TorrentDraft(source: .link(link), name: Links.torrentName(link) ?? "Magnet link")) }
        }
    }

    /// What is not added yet stays out.
    public func abandon() {
        isAbandoned = true
        looking?.cancel()
    }

    /// Returns whether everything was added, and the new downloads, the newest last. What failed
    /// stays in the form, with the reason in `error`.
    public func submit() async -> (isDone: Bool, added: [DownloadID]) {
        guard canSubmit else { return (false, []) }
        let items: [Item]
        do throws(EngineError) {
            items = try self.items(with: options())
        } catch {
            self.error = error.message
            hasWrongOption = true
            return (false, [])
        }
        isBusy = true
        error = nil
        hasWrongOption = false
        defer { isBusy = false }

        var failures: [(item: Item, reason: String)] = []
        var added: [DownloadID] = []
        for item in items where !isAbandoned {
            do throws(EngineError) {
                added.append(try await engine.add(item.request))
                if let file = item.file { torrents.removeAll { $0 === file } }
            } catch {
                failures.append((item, error.message))
            }
        }
        if failures.isEmpty { return (true, added) }
        if failures.count < items.count {
            text = failures.filter { $0.item.file == nil }.map(\.item.name).joined(separator: "\n")
        }
        error = Self.describe(failures.map { ($0.item.name, $0.reason) }, of: items.count)
        return (false, added)
    }

    private struct Item {
        var name: String
        /// `nil` for a line of text.
        var file: TorrentDraft?
        var request: AddRequest
    }

    /// For all of them. Throws what is wrong with one.
    private func options() throws(EngineError) -> AddRequest {
        guard let speedLimit = limit.value else { throw EngineError(SpeedLimitField.complaint) }
        var options = AddRequest(
            url: "", directory: directory, connections: connections == defaults.connections ? nil : connections,
            speedLimit: speedLimit, startPaused: startsPaused, priority: priority)
        guard isSingleFile else { return options }
        let name = filename.trimmingCharacters(in: .whitespaces)
        options.filename = name.isEmpty ? nil : name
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

    private func items(with options: AddRequest) -> [Item] {
        links.map { link in
            var request = options
            request.url = link
            let torrent = torrents.first { $0.source == .link(link) }
            return Item(name: link, request: torrent?.request(options) ?? request)
        }
            + torrents.filter(\.isFile).map { Item(name: $0.name, file: $0, request: $0.request(options)) }
    }

    /// Names what failed only if there is more than one it could be about.
    static func describe(_ failures: [(name: String, reason: String)], of total: Int) -> String {
        let shown = 3
        if total == 1 { return failures[0].reason }
        var lines = ["\(failures.count) of \(total) downloads could not be added:"]
        lines += failures.prefix(shown).map { "\($0.name): \($0.reason)" }
        if failures.count > shown { lines.append("… and \(failures.count - shown) more") }
        return lines.joined(separator: "\n")
    }
}

extension TorrentDraft {
    public var isFile: Bool { if case .file = source { true } else { false } }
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
