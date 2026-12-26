import Foundation

@testable import LdmKit

func download(
    _ id: DownloadID, _ state: DownloadState, downloaded: UInt64 = 0, name: String? = nil, total: UInt64? = 100,
    folder: String = "/downloads", error: String? = nil, priority: DownloadPriority = .normal
) -> Download {
    Download(
        id: id, url: "https://example.com/\(id)", filename: name ?? "\(id).iso", directory: folder,
        state: state, total: total, downloaded: downloaded, error: error, priority: priority)
}

let film = [
    TorrentFile(index: 0, path: "Film/Part 10.mkv", size: 100, downloaded: 50),
    TorrentFile(index: 1, path: "Film/Extras/Making of.mkv", size: 40, downloaded: 10),
    TorrentFile(index: 2, path: "Film/Part 2.mkv", size: 60, downloaded: 60),
    TorrentFile(index: 3, path: "Film/Extras/Poster.png", size: 10, selected: false),
]

let clip = MediaPreview(
    url: "https://video.test/watch?v=1", title: "Clip", author: "Ada", site: "VideoTest", duration: 635,
    qualities: [
        MediaQuality(height: 2160, fps: 60, isHDR: true, size: 1_270_000_000),
        MediaQuality(height: 1080, size: 310_000_000), MediaQuality(height: 480),
    ],
    audioSize: 10_000_000,
    subtitles: [
        Subtitle(language: "en-GB", name: "English"), Subtitle(language: "bn", name: "Bangla"),
        Subtitle(language: "de", name: "", isAutomatic: true),
    ])

/// Leaves no files behind in the preferences of whoever runs the tests.
final class ForgetfulDefaults: UserDefaults, @unchecked Sendable {
    private var values: [String: Any] = [:]

    override func object(forKey key: String) -> Any? { values[key] }
    override func string(forKey key: String) -> String? { values[key] as? String }
    override func bool(forKey key: String) -> Bool { values[key] as? Bool ?? false }
    override func set(_ value: Any?, forKey key: String) { values[key] = value }
    override func set(_ value: Bool, forKey key: String) { values[key] = value }
    override func set(_ value: Int, forKey key: String) { values[key] = value }
}

/// Remembers what it was asked and refuses what it is told to refuse.
@MainActor
final class FakeEngine: Engine {
    private(set) var calls: [String] = []
    private(set) var requests: [AddRequest] = []
    private(set) var changes: [SettingsChange] = []
    var refusals: [String: String] = [:]
    /// Of links that are in the list already.
    var known: [String: DownloadID] = [:]
    nonisolated let abilities: Abilities
    var settings = EngineSettings(downloadDirectory: "/downloads")
    var delay = Duration.zero
    var currentDetails = DownloadDetails()
    var currentStatistics = Statistics()
    var preview = TorrentPreview(name: "Film", files: film)
    var page = PageLinks(title: "", links: [])
    var media: Result<MediaPreview, EngineError> = .success(clip)
    var tools = MediaTools(isReady: true)
    var savedLogins: [Login] = []
    private var lastID: DownloadID = 0

    init(_ abilities: Abilities = .computer) {
        self.abilities = abilities
    }

    private func record(_ call: String) async throws(EngineError) {
        if delay > .zero { try? await Task.sleep(for: delay) }
        calls.append(call)
        if let reason = refusals[call] { throw EngineError(reason) }
    }

    func add(_ request: AddRequest) async throws(EngineError) -> DownloadID {
        requests.append(request)
        try await record("add \(request.url)")
        if request.refusesKnown, let id = known[request.url] { throw EngineError("It is there", .known(id)) }
        lastID += 1
        return lastID
    }

    func pause(_ id: DownloadID) async throws(EngineError) { try await record("pause \(id)") }
    func resume(_ id: DownloadID) async throws(EngineError) { try await record("resume \(id)") }
    func cancel(_ id: DownloadID) async throws(EngineError) { try await record("cancel \(id)") }
    func remove(_ id: DownloadID, deleteFile: Bool) async throws(EngineError) {
        try await record("remove \(id)\(deleteFile ? " with file" : "")")
    }
    nonisolated func post(removing id: DownloadID, deleteFile: Bool) {
        MainActor.assumeIsolated { calls.append("remove \(id)\(deleteFile ? " with file" : "")") }
    }
    func setSpeedLimit(_ id: DownloadID, to limit: UInt64) async throws(EngineError) {
        try await record("limit \(id) to \(limit)")
    }
    func setPriority(_ id: DownloadID, to priority: DownloadPriority) async throws(EngineError) {
        try await record("priority \(id) \(priority)")
    }
    func selectFiles(_ id: DownloadID, _ files: [Int]) async throws(EngineError) {
        try await record("files \(id) \(files)")
    }
    func pauseAll() async throws(EngineError) { try await record("pause all") }
    func resumeAll() async throws(EngineError) { try await record("resume all") }
    func details(of id: DownloadID) async throws(EngineError) -> DownloadDetails {
        try await record("details \(id)")
        return currentDetails
    }
    func statistics() async throws(EngineError) -> Statistics {
        try await record("statistics")
        return currentStatistics
    }
    func inspect(_ torrent: TorrentSource) async throws(EngineError) -> TorrentPreview {
        try await record("inspect")
        return preview
    }
    func move(_ id: DownloadID, to place: QueueMove) async throws(EngineError) {
        try await record("move \(id) \(place)")
    }
    func setStart(_ id: DownloadID, at time: Date?) async throws(EngineError) {
        try await record("start \(id) \(time.map { String($0.unixSeconds) } ?? "now")")
    }
    func relocate(_ id: DownloadID, filename: String?, directory: String?) async throws(EngineError) {
        try await record("relocate \(id) \(filename ?? directory ?? "")")
    }
    func renew(_ id: DownloadID, with link: String) async throws(EngineError) {
        try await record("renew \(id) \(link)")
    }
    func awaitLink(_ id: DownloadID, _ awaits: Bool) async throws(EngineError) {
        try await record("await \(id) \(awaits)")
    }
    func unpack(_ id: DownloadID) async throws(EngineError) { try await record("unpack \(id)") }

    /// Like the real one, but knows only one pattern.
    func readLinks(in text: String) async throws(EngineError) -> [FoundLink] {
        Links.find(in: text).flatMap { link in
            link.contains("[1-3]") ? (1...3).map { link.replacing("[1-3]", with: "\($0)") } : [link]
        }.map { link in
            let name = link.split(separator: "/").last.map(String.init) ?? ""
            let kind: LinkKind =
                if Links.isTorrent(link) { .torrent } else if link.contains("video.test") { .media } else {
                    name.contains(".") ? .file : .page
                }
            let category = name.hasSuffix(".zip") ? "archive" : name.hasSuffix(".pdf") ? "document" : nil
            return FoundLink(url: link, kind: kind, filename: kind == .file ? name : nil, category: category)
        }
    }
    func links(onPage link: String) async throws(EngineError) -> PageLinks {
        try await record("page \(link)")
        return page
    }
    func inspectMedia(_ link: String) async throws(EngineError) -> MediaPreview {
        try await record("media \(link)")
        return try media.get()
    }
    func mediaTools() async throws(EngineError) -> MediaTools {
        try await record("tools")
        // Everything is there the second time that somebody asks.
        if let progress = tools.progress {
            tools = progress < 0.5 ? MediaTools(progress: 0.5) : MediaTools(isReady: true)
            if tools.isReady { media = .success(clip) }
        }
        return tools
    }
    func installMediaTools() async throws(EngineError) -> MediaTools {
        try await record("install")
        tools.progress = 0
        return tools
    }
    func removeMediaTools() async throws(EngineError) -> MediaTools {
        try await record("uninstall")
        tools = MediaTools()
        return tools
    }
    func logins() async throws(EngineError) -> [Login] { savedLogins }
    func setLogin(host: String, username: String, password: String) async throws(EngineError) -> [Login] {
        try await record("login \(host) \(username)")
        savedLogins.append(Login(host: host, username: username))
        return savedLogins
    }
    func removeLogin(host: String) async throws(EngineError) -> [Login] {
        savedLogins.removeAll { $0.host == host }
        return savedLogins
    }
    func setWhenDone(_ action: WhenDone) async throws(EngineError) { try await record("then \(action)") }

    func updateSettings(_ change: SettingsChange) async throws(EngineError) -> EngineSettings {
        try await record("settings")
        changes.append(change)
        if let value = change.connections { settings.connections = min(value, 32) }
        if let value = change.maxConcurrent { settings.maxConcurrent = value }
        if let value = change.maxRetries { settings.maxRetries = value }
        if let value = change.speedLimit { settings.speedLimit = value }
        if let value = change.uploadLimit { settings.uploadLimit = value }
        if let value = change.downloadDirectory { settings.downloadDirectory = value }
        if let value = change.githubProxies { settings.githubProxies = value }
        if let value = change.trackerLists { settings.trackerLists = value }
        if let value = change.categories { settings.categories = value }
        if let value = change.proxy { settings.proxy = value }
        if let value = change.runAfter { settings.runAfter = value }
        if let value = change.slowNow { settings.slowNow = value }
        if let value = change.slowLimit { settings.slowLimit = value }
        return settings
    }
}

@MainActor
func eventually(_ condition: () -> Bool) async -> Bool {
    for _ in 0..<500 {
        if condition() { return true }
        try? await Task.sleep(for: .milliseconds(10))
    }
    return false
}
