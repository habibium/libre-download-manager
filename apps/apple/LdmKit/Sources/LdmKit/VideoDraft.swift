import Foundation
import Observation

extension MediaPreview {
    /// Those that the site tells.
    fileprivate var heights: [Int] { qualities.map(\.height).filter { $0 > 0 } }
}

/// A video or a list of videos in the add dialog, with what can be chosen about it.
@MainActor
@Observable
public final class VideoDraft {
    public enum Progress: Equatable {
        case looking
        /// Nothing goes without them, and nobody has asked for them yet.
        case needsPrograms
        case failed(EngineError)
        case ready
    }

    public let link: String
    public private(set) var progress = Progress.looking
    public private(set) var preview: MediaPreview?
    public private(set) var picture: Data?
    public let programs: VideoPrograms
    public var quality: VideoQuality
    public var playsEverywhere: Bool
    /// Languages.
    public var subtitles: Set<String> = []
    /// Of a list, by index.
    public private(set) var chosen: Set<Int> = []

    @ObservationIgnored private let engine: any Engine
    @ObservationIgnored private let settings: MediaSettings
    @ObservationIgnored private var search: Task<Void, Never>?

    init(link: String, engine: any Engine, settings: MediaSettings) {
        self.link = link
        self.engine = engine
        self.settings = settings
        programs = VideoPrograms(engine: engine)
        quality = settings.quality
        playsEverywhere = settings.playsEverywhere
    }

    // MARK: Looking

    public func startLooking() {
        search = Task { await look() }
    }

    /// Returns once it is known what is there.
    func settled() async {
        await search?.value
    }

    public func look() async {
        progress = .looking
        do throws(EngineError) {
            show(try await engine.inspectMedia(link))
            // Videos may work without all of them, only not as well.
            await programs.load()
        } catch {
            guard error.kind == .needsTools else {
                progress = .failed(error)
                return
            }
            progress = .needsPrograms
            await programs.load()
            // Somebody else may have asked for them.
            if programs.tools?.isReady == true { await lookAgain() }
        }
    }

    public func getPrograms() async {
        await programs.install()
        guard programs.tools?.isReady == true else { return }
        let again = Task { await lookAgain() }
        search = again
        await again.value
    }

    /// Once only, or an engine that contradicts itself would be asked for ever.
    private func lookAgain() async {
        progress = .looking
        do throws(EngineError) {
            show(try await engine.inspectMedia(link))
        } catch {
            progress = .failed(error)
        }
    }

    func show(_ new: MediaPreview) {
        preview = new
        picture = new.thumbnail.flatMap { Data(base64Encoded: $0) }
        quality = start(new)
        subtitles = Set(settings.subtitles.compactMap { Self.match($0, new.subtitles) })
        chosen = Set(new.entries.indices)
        progress = .ready
    }

    /// The choice that comes closest to the settings.
    private func start(_ new: MediaPreview) -> VideoQuality {
        let wanted = settings.quality
        if !new.entries.isEmpty { return wanted }
        if new.qualities.isEmpty { return wanted.hasPicture ? .sound : wanted }
        guard let best = new.heights.first, let least = new.heights.last else {
            return wanted.hasPicture ? .best : wanted
        }
        guard case .height(let height) = wanted else { return wanted }
        if height >= best { return .best }
        return .height(new.heights.first { $0 <= height } ?? least)
    }

    /// "en" also finds "en-GB".
    private static func match(_ language: String, _ subtitles: [Subtitle]) -> String? {
        (subtitles.first { $0.language == language } ?? subtitles.first { $0.language.hasPrefix(language + "-") })?
            .language
    }

    // MARK: Choices

    public var isList: Bool { preview?.entries.isEmpty == false }

    public var qualities: [VideoQuality] {
        guard let preview, !isList else { return settings.qualities }
        return (preview.qualities.isEmpty ? [] : [.best] + preview.heights.map(VideoQuality.height)) + [.sound, .mp3]
    }

    /// "1080p · 310 MB"
    public func title(of quality: VideoQuality) -> String {
        guard let preview, !isList else { return quality.title }
        func with(_ size: UInt64?, _ name: String) -> String {
            size.map { "\(name) · \(Format.roundSize($0))" } ?? name
        }
        switch quality {
        case .height(let height):
            guard let known = preview.qualities.first(where: { $0.height == height }) else { return quality.title }
            return with(known.size, known.name)
        case .sound: return with(preview.audioSize, quality.title)
        default: return quality.title
        }
    }

    /// "Blender · YouTube · 10:35"
    public var facts: String {
        guard let preview else { return "" }
        let length = preview.isLive ? "Live now" : preview.duration.map(Format.playingTime)
        let parts = [preview.author, preview.site, isList ? "" : length ?? ""]
        return parts.filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// "None", "English", "English and 2 more"
    public var subtitleSummary: String {
        let names = (preview?.subtitles ?? []).filter { subtitles.contains($0.language) }.map(\.title)
        return switch names.count {
        case 0: "None"
        case 1, 2: names.joined(separator: " and ")
        default: "\(names[0]) and \(names.count - 1) more"
        }
    }

    public func toggle(_ subtitle: Subtitle) {
        if subtitles.remove(subtitle.language) == nil { subtitles.insert(subtitle.language) }
    }

    public func toggle(_ entry: Int) {
        if chosen.remove(entry) == nil { chosen.insert(entry) }
    }

    public func chooseAll(_ isChosen: Bool) {
        chosen = isChosen ? Set(preview?.entries.indices ?? 0..<0) : []
    }

    /// "24 videos", "3 of 24 videos"
    public var listSummary: String {
        let count = preview?.entries.count ?? 0
        let videos = Format.count(count, "video", "videos")
        return chosen.count == count ? videos : "\(chosen.count) of \(videos)"
    }

    // MARK: Adding

    /// The page can still be saved as it is.
    var hasNone: Bool { if case .failed(let error) = progress { error.kind == .noMedia } else { false } }

    /// Not with a list from which nothing was chosen, or without the programs.
    var canBeAdded: Bool {
        switch progress {
        case .looking, .failed: true
        case .needsPrograms: false
        case .ready: !isList || !chosen.isEmpty
        }
    }

    private var media: MediaRequest {
        let known = preview?.subtitles.map(\.language) ?? []
        // Nobody knows which ones the videos of a list have.
        let wanted = isList && known.isEmpty ? settings.subtitles : known.filter(subtitles.contains)
        return quality.request(playsEverywhere: playsEverywhere, subtitles: wanted)
    }

    func items(_ options: AddRequest) -> [Adder.Item] {
        var request = options
        request.media = media
        guard let preview, isList else {
            request.url = preview?.url ?? link
            return [Adder.Item(name: preview?.title ?? link, request: request)]
        }
        request.filename = nil
        request.folder = preview.title.isEmpty ? nil : preview.title
        return chosen.sorted().map { index in
            var request = request
            request.url = preview.entries[index].url
            return Adder.Item(name: preview.entries[index].title, request: request)
        }
    }
}
