import Foundation
import Observation

/// Offers each link in the clipboard once.
@MainActor
@Observable
public final class ClipboardOffers {
    public enum Finding: Sendable, Equatable {
        /// The links, and what to call them.
        case links([String], title: String)
        /// The system says that there is one, but would ask the user before it lets the app read it.
        case hidden

        public var text: String {
            switch self {
            case .links(_, let title): title
            case .hidden: "Link in the clipboard"
            }
        }
    }

    private static let preference = "OffersClipboardLinks"
    private static let latest = "LatestClipboard"

    public var isOn: Bool {
        didSet {
            memory.set(isOn, forKey: Self.preference)
            if !isOn { finding = nil }
        }
    }
    public private(set) var finding: Finding?
    @ObservationIgnored private let memory: UserDefaults
    @ObservationIgnored private var offered: Set<String> = []

    public init(memory: UserDefaults = .standard) {
        self.memory = memory
        isOn = memory.object(forKey: Self.preference) as? Bool ?? true
    }

    /// Whether the clipboard has changed since the last call. `count` is the system's number of changes.
    public func isNews(_ count: Int) -> Bool {
        guard isOn, memory.object(forKey: Self.latest) as? Int != count else { return false }
        memory.set(count, forKey: Self.latest)
        finding = nil
        return true
    }

    /// For what this app has put there itself.
    public func ignore(_ count: Int) {
        _ = isNews(count)
    }

    /// Not for prose that merely mentions a link, for mere web pages, or for what is in the list already.
    public func consider(_ text: String, for downloads: DownloadsModel) async {
        guard isOn, Links.only(in: text) != nil else { return }
        let engine = downloads.engine
        guard let found = try? await engine.readLinks(in: text) else { return }
        let known = Set(downloads.list.items.map(\.base.url))
        let useful = found.filter { link in
            switch link.kind {
            case .file, .torrent: !known.contains(link.url)
            case .media: engine.abilities.fetchesVideos && !known.contains(link.url)
            case .page: false
            }
        }
        guard !useful.isEmpty, useful.contains(where: { !offered.contains($0.url) }) else { return }
        offered.formUnion(useful.map(\.url))
        let title =
            switch (useful.count, useful[0].kind) {
            case (1, .media): "Link to a video: \(Links.host(of: useful[0].url) ?? useful[0].url)"
            case (1, _): "Link in the clipboard: \(useful[0].title)"
            default: "\(useful.count) links in the clipboard"
            }
        finding = .links(Links.lines(of: text), title: title)
    }

    public func considerHidden() {
        if isOn { finding = .hidden }
    }

    public func dismiss() {
        finding = nil
    }
}
