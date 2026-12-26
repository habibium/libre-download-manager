import Foundation
import LdmKit
import LdmPhone

/// Holds made-up downloads that never move, and answers what the views ask.
actor StillEngine: PhoneEngine {
    private var receive: (@MainActor @Sendable (EngineMessage) -> Void)?
    private var settings = EngineSettings(downloadDirectory: NSHomeDirectory() + "/Documents")
    private var status = EngineStatus()

    func start(_ receive: @escaping @MainActor @Sendable (EngineMessage) -> Void) async {
        self.receive = receive
        await receive(.snapshot(Made.downloads, settings, status))
    }

    func updateSettings(_ change: SettingsChange) async throws(EngineError) -> EngineSettings {
        if let hours = change.slowHours { settings.slowHours = hours }
        if let hours = change.downloadHours { settings.downloadHours = hours }
        if let slowNow = change.slowNow { settings.slowNow = slowNow }
        status = EngineStatus(
            waitsUntil: settings.downloadHours.isOn ? .now + 5400 : nil, isSlow: settings.slowNow)
        await receive?(.settings(settings))
        await receive?(.status(status))
        return settings
    }

    func details(of id: DownloadID) async throws(EngineError) -> DownloadDetails {
        let speeds = (0..<200).map { UInt64(6_000_000 + 1_800_000 * sin(Double($0) / 9)) }
        return DownloadDetails(
            map: (0..<256).map { $0 % 64 < 38 ? 100 : 0 }, speedHistory: speeds,
            connections: (0..<4).map { Connection(position: UInt64($0) * 103_000_000 + 61_000_000, speed: 1_500_000) },
            sources: [Source(host: "downloads.example.org", state: .active, connections: 4, speed: 6_000_000)],
            averageSpeed: 6_000_000, peakSpeed: 7_800_000, activeSeconds: 200)
    }

    func statistics() async throws(EngineError) -> Statistics {
        Statistics(
            speed: 6_200_000, speedHistory: (0..<300).map { UInt64(6_000_000 + 1_500_000 * cos(Double($0) / 7)) })
    }

    func readLinks(in text: String) async throws(EngineError) -> [FoundLink] {
        Links.find(in: text).flatMap { link in
            link.contains("[001-120]")
                ? (1...120).map { link.replacing("[001-120]", with: String(format: "%03d", $0)) } : [link]
        }.map { FoundLink(url: $0, kind: $0.contains("youtu") ? .media : .file, category: "picture") }
    }

    func links(onPage link: String) async throws(EngineError) -> PageLinks {
        let names = [("handbook.pdf", "document"), ("photos-2026.zip", "archive"), ("slides.pdf", "document")]
        return PageLinks(
            title: "Course material",
            links: (0..<24).map { number in
                let (name, category) = names[number % 3]
                return FoundLink(
                    url: "\(link)/\(number)/\(name)", kind: .file, filename: name, category: category,
                    label: "Week \(number + 1)")
            })
    }

    func logins() async throws(EngineError) -> [Login] { [Login(host: "files.example.org", username: "sample")] }

    // Nothing else happens here.
    func add(_ request: AddRequest) async throws(EngineError) -> DownloadID { 1 }
    func pause(_ id: DownloadID) async throws(EngineError) {}
    func resume(_ id: DownloadID) async throws(EngineError) {}
    func cancel(_ id: DownloadID) async throws(EngineError) {}
    func remove(_ id: DownloadID, deleteFile: Bool) async throws(EngineError) {}
    nonisolated func post(removing id: DownloadID, deleteFile: Bool) {}
    func setSpeedLimit(_ id: DownloadID, to limit: UInt64) async throws(EngineError) {}
    func setPriority(_ id: DownloadID, to priority: DownloadPriority) async throws(EngineError) {}
    func selectFiles(_ id: DownloadID, _ files: [Int]) async throws(EngineError) {}
    func pauseAll() async throws(EngineError) {}
    func resumeAll() async throws(EngineError) {}
    func inspect(_ torrent: TorrentSource) async throws(EngineError) -> TorrentPreview { throw .isNotSupported }
    func move(_ id: DownloadID, to place: QueueMove) async throws(EngineError) {}
    func setStart(_ id: DownloadID, at time: Date?) async throws(EngineError) {}
    func relocate(_ id: DownloadID, filename: String?, directory: String?) async throws(EngineError) {}
    func renew(_ id: DownloadID, with link: String) async throws(EngineError) {}
    func unpack(_ id: DownloadID) async throws(EngineError) {}
    func setLogin(host: String, username: String, password: String) async throws(EngineError) -> [Login] { [] }
    func removeLogin(host: String) async throws(EngineError) -> [Login] { [] }

    func downloads() async -> [Download] { [] }
    func handOver(pieceSize: UInt64) async -> [PieceOrder] { [] }
    func takeBack(_ piece: FinishedPiece) async throws(EngineError) {}
    func endHandOver() async {}
    func hold() async {}
    func release() async {}
}

/// As they could stand in anybody's list.
private enum Made {
    static let downloads: [Download] = {
        let folder = NSHomeDirectory() + "/Documents"
        var id: DownloadID = 0
        func make(
            _ name: String, _ state: DownloadState, _ category: String, _ summary: String, done: UInt64 = 412_000_000,
            edit: (inout Download) -> Void = { _ in }
        ) -> Download {
            id += 1
            var download = Download(
                id: id, url: "https://downloads.example.org/\(id)", filename: name, directory: folder, state: state,
                total: 412_000_000, downloaded: done, resumable: true, createdAt: .now - 4_000,
                text: DisplayText(
                    engineStatus: summary, size: "", speed: "", eta: "", upload: "", summary: summary))
            download.category = category
            edit(&download)
            return download
        }
        return [
            make(
                "Invoice archive.zip", .failed, "archive", "Failed: the server answered 403 Forbidden", done: 90_000_000
            ) {
                $0.error = "the server answered 403 Forbidden"
                $0.page = "https://accounts.example.org/invoices"
                $0.needsNewLink = true
            },
            make("results", .completed, "document", "61.0 kB") { $0.isPage = true },
            make("icon set.zip", .completed, "archive", "18.0 MB") { $0.unpacked = folder + "/icon set" },
            make("photos.zip", .completed, "archive", "220.0 MB"),
            make("fedora-workstation-44.iso", .queued, "archive", "Queued · 0 B of 2.3 GB", done: 0),
            make("nightly image.img.xz", .queued, "archive", "Starts at 02:00 · 0 B of 1.9 GB", done: 0) {
                $0.startAt = .now + 6 * 3600
            },
            make("Lecture notes.pdf", .completed, "document", "2.1 MB") { $0.isVerified = true },
            make(
                "blender-5.1.0.dmg", .downloading, "program", "245.0 MB of 412.0 MB · 6.2 MB/s · 27 s left",
                done: 245_000_000
            ) {
                $0.speed = 6_200_000
                $0.connections = 4
                $0.priority = .high
            },
        ]
    }()
}
