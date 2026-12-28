import Foundation
import Observation

/// Everything that a web page leads to, to choose from.
@MainActor
@Observable
public final class PageForm: Identifiable {
    public enum Progress: Equatable {
        case idle
        case looking
        case failed(String)
        case ready
    }

    public enum Filter: Hashable, Sendable {
        /// Everything that is no mere web page.
        case files
        /// `FileCategory.id`
        case category(String)
        case torrents
        case videos
        case pages
    }

    public struct Row: Identifiable, Sendable, Equatable {
        /// Its place on the page.
        public let id: Int
        public let link: FoundLink
    }

    public var address: String
    public private(set) var progress = Progress.idle
    /// Those that the page has, each with its number.
    public private(set) var filters: [(filter: Filter, count: Int)] = []
    public var filter = Filter.files {
        didSet { if filter != oldValue { refresh() } }
    }
    public var search = "" {
        didSet { if search != oldValue { refresh() } }
    }
    public private(set) var visible: [Row] = []
    public private(set) var chosen: Set<Int> = []
    /// Below the download folder. Nothing puts the files there directly.
    public var folder = ""
    public private(set) var error: String?
    public private(set) var isBusy = false
    public let adder = Adder()

    public let categories: [FileCategory]
    @ObservationIgnored private let engine: any Engine
    @ObservationIgnored private let settings: EngineSettings
    @ObservationIgnored private var links: [FoundLink] = []
    /// Where the links are from, even if the address has been changed since.
    @ObservationIgnored private var page = ""
    @ObservationIgnored private var looking: Task<Void, Never>?

    public init(engine: any Engine, settings: EngineSettings, address: String = "") {
        self.engine = engine
        self.settings = settings
        self.address = address
        categories = settings.categories
    }

    // MARK: Looking

    public var canLook: Bool { progress != .looking && !isBusy && !link.isEmpty }

    /// Without "https://" it gets that.
    private var link: String {
        let address = address.trimmingCharacters(in: .whitespacesAndNewlines)
        return address.isEmpty || address.contains("://") ? address : "https://" + address
    }

    public func look() {
        guard canLook else { return }
        let link = link
        address = link
        error = nil
        guard Links.isWebLink(link) else {
            progress = .failed("Enter the address of a web page")
            return
        }
        progress = .looking
        looking = Task {
            do throws(EngineError) {
                let found = try await engine.links(onPage: link)
                if !Task.isCancelled { show(found, of: link) }
            } catch {
                if !Task.isCancelled { progress = .failed(error.message) }
            }
        }
    }

    func show(_ found: PageLinks, of link: String) {
        page = link
        // Videos need programs, so elsewhere their pages are pages like all others.
        links = found.links.map { link in
            var link = link
            if link.kind == .media, !engine.abilities.fetchesVideos { link.kind = .page }
            return link
        }
        folder = found.title.isEmpty ? Links.host(of: link) ?? "" : found.title
        chosen = []
        search = ""
        let all: [Filter] = [.files] + categories.map { .category($0.id) } + [.torrents, .videos, .pages]
        filters = all.map { filter in (filter, links.count { accepts($0, filter) }) }
            .filter { $0.count > 0 || $0.filter == .files }
        filter = filters[0].count > 0 ? .files : filters.last!.filter
        refresh()
        progress = links.isEmpty ? .failed("There are no links on this page") : .ready
    }

    private func accepts(_ link: FoundLink, _ filter: Filter) -> Bool {
        switch filter {
        case .files: link.kind != .page
        case .category(let id): link.kind == .file && link.category == id
        case .torrents: link.kind == .torrent
        case .videos: link.kind == .media
        case .pages: link.kind == .page
        }
    }

    private func refresh() {
        let wanted = search.trimmingCharacters(in: .whitespaces)
        visible = links.enumerated().filter { _, link in
            accepts(link, filter)
                && (wanted.isEmpty || link.title.localizedCaseInsensitiveContains(wanted)
                    || link.label.localizedCaseInsensitiveContains(wanted)
                    || link.url.localizedCaseInsensitiveContains(wanted))
        }.map { Row(id: $0, link: $1) }
    }

    public func title(of filter: Filter) -> String {
        switch filter {
        case .files: "All Files"
        case .category(let id): categories.first { $0.id == id }?.name ?? id
        case .torrents: "Torrents"
        case .videos: "Pages With Videos"
        case .pages: "Web Pages"
        }
    }

    // MARK: Choosing

    public func toggle(_ id: Int) {
        if chosen.remove(id) == nil { chosen.insert(id) }
    }

    public var areAllVisibleChosen: Bool { !visible.isEmpty && visible.allSatisfy { chosen.contains($0.id) } }

    /// Leaves alone what filter and search hide.
    public func chooseVisible(_ isChosen: Bool) {
        let ids = visible.map(\.id)
        if isChosen { chosen.formUnion(ids) } else { chosen.subtract(ids) }
    }

    /// "12 of 60 chosen"
    public var summary: String { "\(chosen.count) of \(links.count) chosen" }

    // MARK: Adding

    public var canSubmit: Bool { progress == .ready && !chosen.isEmpty && !isBusy }

    public func abandon() {
        looking?.cancel()
        adder.abandon()
    }

    /// As with `AddForm`. What failed stays chosen.
    public func submit() async -> (isDone: Bool, added: [DownloadID]) {
        guard canSubmit else { return (false, []) }
        isBusy = true
        defer { isBusy = false }
        error = nil
        let folder = folder.trimmingCharacters(in: .whitespaces)
        let ids = chosen.sorted()
        let items = ids.map { id in
            var request = AddRequest(url: links[id].url)
            request.referrer = links[id].kind == .torrent ? nil : page
            request.folder = folder.isEmpty ? nil : folder
            if links[id].kind == .media { request.media = settings.media.request }
            return Adder.Item(name: links[id].title, request: request)
        }
        let outcome = await adder.add(items, with: engine)
        if outcome.failures.isEmpty { return (true, outcome.added) }
        let failed = Set(outcome.failures.map(\.item.request.url))
        chosen = Set(ids.filter { failed.contains(links[$0].url) })
        error = Adder.describe(outcome.failures.map { ($0.item.name, $0.reason) }, of: items.count)
        return (false, outcome.added)
    }
}
