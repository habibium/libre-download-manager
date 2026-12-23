import Foundation
import LdmKit
import Testing

@testable import LdmDaemon

/// Offers torrents on this computer: `cargo build -p ldm-torrent --example offer`.
private let offer = programs?.appending(path: "examples/offer")

// One after the other, because the example always uses the same port.
@Suite(
    .serialized, .enabled(if: offer.map { FileManager.default.isExecutableFile(atPath: $0.path) } ?? false),
    .timeLimit(.minutes(1)))
@MainActor
struct TorrentTests {
    let fixture: Fixture
    let sender = Process()
    /// A folder with five files.
    let magnet: String
    let file: String

    init() throws {
        // Otherwise the engine would talk to strangers.
        setenv("LDM_TORRENT_NODES", "", 1)
        fixture = try Fixture()
        sender.executableURL = offer
        let output = Pipe()
        sender.standardOutput = output
        try sender.run()
        var text = ""
        while !text.contains("For an Android device") {
            let more = output.fileHandleForReading.availableData
            if more.isEmpty { throw WaitedInVain(what: "torrents, port 8802 may be taken") }
            text += String(decoding: more, as: UTF8.self)
        }
        let lines = text.split(separator: "\n").map(String.init)
        magnet = try #require(lines.first { $0.hasPrefix("magnet:") })
        file = try #require(lines.first { $0.hasSuffix(".torrent") })
    }

    private func finish() {
        kill(sender.processIdentifier, SIGKILL)
    }

    private func existing(_ paths: String...) -> [Bool] {
        paths.map { FileManager.default.fileExists(atPath: fixture.downloads.appending(path: $0).path) }
    }

    @Test func onlyChosenFilesArrive() async throws {
        defer { finish() }
        let (engine, model) = try await fixture.startConnected()
        let form = AddForm(engine: engine, settings: try #require(model.settings))
        form.text = magnet
        try await until("the files") { form.torrents.first?.progress == .ready }
        let draft = form.torrents[0]
        #expect(draft.name == "Conference 2026")
        #expect(draft.files.count == 5)
        for row in draft.files.rows where row.node.name == "Talks" { draft.files.toggle(row.id) }
        #expect(draft.files.chosen.count == 3)
        let result = await form.submit()
        #expect(result.isDone, "\(form.error ?? "")")
        let id = try #require(result.added.first)

        try await until("the torrent") { model.list[id]?.kind == .torrent }
        try await until("the end") { model.list[id]?.state.hasFile == true }
        #expect(model.list[id]?.isVerified == true)
        #expect(
            existing("Conference 2026/readme.txt", "Conference 2026/Talks/01 Opening.mkv") == [true, false])

        let details = DetailsModel(downloads: model)
        let following = Task { await details.follow(id) }
        defer { following.cancel() }
        try await until("the tree") { details.files != nil }
        #expect(details.files?.chosen.count == 3)
        #expect(details.infoHash?.count == 40)
        for row in details.files?.rows ?? [] where row.node.name == "Talks" { details.toggleOpen(row.id) }
        let talk = try #require(details.files?.rows.first { $0.node.name == "01 Opening.mkv" })
        details.toggle(talk.id)
        try await until("the other file") { existing("Conference 2026/Talks/01 Opening.mkv") == [true] }

        try await until("seeding") { model.list[id]?.state == .seeding }
        model.perform(.pause, on: [id])
        try await until("the end of seeding") { model.list[id]?.state == .completed }
    }

    @Test func webLinksToTorrentsShowTheirFiles() async throws {
        defer { finish() }
        let (engine, model) = try await fixture.startConnected()
        let form = AddForm(engine: engine, settings: try #require(model.settings), offer: Offer(links: [file]))
        try await until("the files") { form.torrents.first?.progress == .ready }
        #expect(form.torrents.first?.files.count == 5)
        form.startsPaused = true
        let result = await form.submit()
        let id = try #require(result.added.first)
        try await until("the torrent") { model.list[id]?.kind == .torrent }
        #expect(model.list[id]?.state == .paused)
    }
}
