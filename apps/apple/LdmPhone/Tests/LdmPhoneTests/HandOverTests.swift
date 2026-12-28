import Foundation
import LdmKit
import Testing

#if canImport(CryptoKit)
    import CryptoKit
#endif
#if canImport(FoundationNetworking)
    import FoundationNetworking
#endif

@testable import LdmPhone

/// Folder with `ldm-testserver`. Tests that need a server are skipped without it.
let programs = ProcessInfo.processInfo.environment["LDM_TEST_PROGRAMS"].map { URL(filePath: $0) }

/// The app from the engine to the list, with a session that does not survive it.
@MainActor
final class Phone {
    let engine: EmbeddedEngine
    let model: DownloadsModel
    let inbox: PieceInbox
    let downloader: SessionDownloader
    let handOver: HandOverCoordinator

    init(home: URL) async {
        let folders = AppFolders(home: home)
        engine = EmbeddedEngine(folders: folders)
        inbox = PieceInbox(folder: folders.pieces)
        downloader = SessionDownloader(configuration: .default, inbox: inbox)
        handOver = HandOverCoordinator(engine: engine, downloader: downloader, inbox: inbox)
        let model = DownloadsModel(engine: engine)
        self.model = model
        await engine.start { model.receive($0) }
    }

    /// Slow enough to be caught in the middle. The limit does not apply to the system's downloads.
    func add(_ url: String) async throws -> DownloadID {
        _ = try await engine.updateSettings(SettingsChange { $0.speedLimit = 6_000_000 })
        return try await engine.add(AddRequest(url: url))
    }

    func reached(_ bytes: UInt64, _ id: DownloadID) async throws {
        try await until("progress") { (self.model.list[id]?.download.downloaded ?? 0) > bytes }
    }

    func hasFetchedEverything() async throws {
        for _ in 0..<2000 {
            if await downloader.unfinished().isEmpty { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        throw WaitedInVain(what: "the system's downloads")
    }

    func completed(_ id: DownloadID) async throws -> URL {
        try await until("completion") { self.model.list[id]?.state == .completed }
        return try #require(model.list[id]?.download.file)
    }
}

struct WaitedInVain: Error {
    var what: String
}

@MainActor
func until(_ what: String, _ condition: () -> Bool) async throws {
    for _ in 0..<2000 {
        if condition() { return }
        try await Task.sleep(for: .milliseconds(10))
    }
    throw WaitedInVain(what: what)
}

@Suite(.enabled(if: programs != nil), .timeLimit(.minutes(1)))
@MainActor
struct HandOverTests {
    let server = Process()
    let address: String
    let home = URL(filePath: "/tmp/ldm-\(UInt32.random(in: 0...UInt32.max))", directoryHint: .isDirectory)

    init() throws {
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        server.executableURL = programs!.appending(path: "ldm-testserver")
        server.arguments = ["--port", "0"]
        let output = Pipe()
        server.standardOutput = output
        try server.run()
        var text = ""
        while !text.contains("\n") {
            text += String(decoding: output.fileHandleForReading.availableData, as: UTF8.self)
        }
        address = String(try #require(text.firstMatch(of: /Index: (\S+)\//)).1)
    }

    private func finish() {
        kill(server.processIdentifier, SIGKILL)
        try? FileManager.default.removeItem(at: home)
    }

    private func expectIntact(_ file: URL, _ path: String) throws {
        #if canImport(CryptoKit)
            let sum = try SHA256.hash(data: Data(contentsOf: file)).map { String(format: "%02x", $0) }.joined()
        #else
            let sum = try output("/usr/bin/sha256sum", file.path)
        #endif
        #expect(try sum == output(programs!.path + "/ldm-testserver", "--sha256", path))
    }

    private func output(_ program: String, _ arguments: String...) throws -> String {
        let process = Process()
        process.executableURL = URL(filePath: program)
        process.arguments = arguments
        let pipe = Pipe()
        process.standardOutput = pipe
        try process.run()
        return String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self).prefix { $0 != " " }
            .description
    }

    @Test func theSystemFetchesTheRest() async throws {
        defer { finish() }
        let phone = await Phone(home: home)
        #expect(phone.model.settings?.maxRetries == 50)
        let id = try await phone.add(address + "/plain.bin")
        try await phone.reached(2_000_000, id)

        await phone.handOver.leave()
        #expect(await phone.engine.downloads().map(\.state) == [.downloading])
        try await phone.hasFetchedEverything()
        #expect(phone.inbox.pieces().count > 5)

        await phone.handOver.comeBack()
        let file = try await phone.completed(id)
        #expect(file.deletingLastPathComponent().path == AppFolders(home: home).documents.path)
        try expectIntact(file, "/plain.bin")
        #expect(phone.inbox.pieces().isEmpty)
    }

    @Test func theEngineGoesOnWhenTheUserComesBackEarly() async throws {
        defer { finish() }
        let phone = await Phone(home: home)
        let id = try await phone.add(address + "/changing.bin")
        try await phone.reached(2_000_000, id)
        await phone.handOver.leave()
        await phone.handOver.comeBack()
        try await phone.reached(4_000_000, id)
        // Steps overlap when the user switches quickly.
        async let first: Void = phone.handOver.leave()
        async let second: Void = phone.handOver.comeBack()
        async let third: Void = phone.handOver.leave()
        _ = await (first, second, third)
        await phone.handOver.comeBack()
        _ = try await phone.engine.updateSettings(SettingsChange { $0.speedLimit = 0 })
        try expectIntact(try await phone.completed(id), "/changing.bin")
    }

    @Test func anEndedAndUpdatedAppPicksUpThePieces() async throws {
        defer { finish() }
        let old = home.appending(path: "old", directoryHint: .isDirectory)
        let new = home.appending(path: "new", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: old, withIntermediateDirectories: true)
        let before = await Phone(home: old)
        let id = try await before.add(address + "/plain.bin")
        try await before.reached(2_000_000, id)
        await before.handOver.leave()
        try await before.hasFetchedEverything()
        await before.downloader.stop()
        await before.engine.shutDown()

        try FileManager.default.moveItem(at: old, to: new)
        let after = await Phone(home: new)
        try await until("the list") { after.model.list[id] != nil }
        #expect(after.model.list[id]?.state == .downloading)
        await after.handOver.wake()
        let file = try await after.completed(id)
        #expect(file.path.hasPrefix(new.path))
        try expectIntact(file, "/plain.bin")
    }

    @Test func queuedDownloadsFollowInTheBackground() async throws {
        defer { finish() }
        let phone = await Phone(home: home)
        _ = try await phone.engine.updateSettings(SettingsChange { $0.maxConcurrent = 1 })
        let first = try await phone.add(address + "/plain.bin")
        let second = try await phone.add(address + "/changing.bin")
        try await phone.reached(1_000_000, first)
        await phone.handOver.leave()
        try await phone.hasFetchedEverything()
        #expect(phone.model.list[second]?.state == .queued)

        await phone.handOver.wake()
        #expect(phone.model.list[first]?.state == .completed)
        #expect(await phone.downloader.unfinished().count > 0)
        #expect(phone.model.list[second]?.state == .downloading)
        await phone.handOver.comeBack()
        try await phone.engine.cancel(second)
    }

    @Test func withoutANetworkDownloadsWait() async throws {
        defer { finish() }
        let phone = await Phone(home: home)
        let id = try await phone.add(address + "/plain.bin")
        try await phone.reached(2_000_000, id)
        await phone.handOver.networkChanged(isOnline: false)
        try await until("the queue") { phone.model.list[id]?.state == .queued }

        // The system waits for the network itself, so it gets the download all the same.
        await phone.handOver.leave()
        #expect(await phone.engine.downloads().map(\.state) == [.downloading])
        try await phone.hasFetchedEverything()
        await phone.handOver.comeBack()
        #expect(await phone.engine.downloads().map(\.state) == [.queued])
        await phone.handOver.networkChanged(isOnline: true)
        try expectIntact(try await phone.completed(id), "/plain.bin")
    }

    @Test func whatCannotContinueStaysHere() async throws {
        defer { finish() }
        let phone = await Phone(home: home)
        let id = try await phone.add(address + "/no-range.bin")
        try await phone.reached(500_000, id)
        await phone.handOver.leave()
        #expect(await phone.downloader.unfinished().isEmpty)
        let before = phone.model.list[id]!.download.downloaded
        try await phone.reached(before + 500_000, id)
        await phone.handOver.comeBack()
        try expectIntact(try await phone.completed(id), "/no-range.bin")
    }

    @Test func aRemovedDownloadLeavesNothingBehind() async throws {
        defer { finish() }
        let phone = await Phone(home: home)
        let id = try await phone.add(address + "/plain.bin")
        try await phone.reached(1_000_000, id)
        await phone.handOver.leave()
        try await phone.engine.remove(id, deleteFile: true)
        try await phone.hasFetchedEverything()
        await phone.handOver.comeBack()
        #expect(await phone.engine.downloads().isEmpty)
        let folders = AppFolders(home: home)
        #expect(!FileManager.default.fileExists(atPath: folders.pieces.path))
        #expect(try FileManager.default.contentsOfDirectory(atPath: folders.documents.path).isEmpty)
    }

    @Test func aChangedFileIsNotMixed() async throws {
        defer { finish() }
        let phone = await Phone(home: home)
        let id = try await phone.add(address + "/changing.bin")
        try await phone.reached(2_000_000, id)
        var change = URLRequest(url: try #require(URL(string: address + "/control/change")))
        change.httpMethod = "POST"
        _ = try await URLSession.shared.data(for: change)
        await phone.handOver.leave()
        try await phone.hasFetchedEverything()
        // Nothing of the new version is accepted, so the system is not asked again.
        await phone.handOver.wake()
        #expect(await phone.downloader.unfinished().isEmpty)
        await phone.handOver.comeBack()
        _ = try await phone.engine.updateSettings(SettingsChange { $0.speedLimit = 0 })
        let file = try await phone.completed(id)
        #expect(try FileManager.default.attributesOfItem(atPath: file.path)[.size] as? Int == 100_000_001)
    }

    @Test func detailsAndStatisticsArrive() async throws {
        defer { finish() }
        let phone = await Phone(home: home)
        let id = try await phone.add(address + "/plain.bin")
        phone.model.raisePriority(of: [id])
        let details = DetailsModel(downloads: phone.model)
        let following = Task { await details.follow(id) }
        defer { following.cancel() }
        try await until("the map") { details.map != nil }
        #expect(details.map?.cells.count == 256)
        try await until("the priority") { phone.model.list[id]?.priority == .high }
        let statistics = try await phone.engine.statistics()
        #expect(statistics.freeSpace ?? 0 > 0)
        do {
            _ = try await phone.engine.inspect(.file("ZGU="))
            Issue.record("this is no torrent")
        } catch {
            #expect(!error.message.isEmpty)
        }
        phone.model.perform(.remove, on: [id])
        phone.model.commitRemoval()
        try await until("the removal") { phone.model.list.isEmpty }
        for _ in 0..<100 where await !phone.engine.downloads().isEmpty { try await Task.sleep(for: .milliseconds(20)) }
        #expect(await phone.engine.downloads().isEmpty)
    }

    /// Paused, so that nobody outside is asked for it.
    @Test func torrentFilesHaveFilesToChoose() async throws {
        defer { finish() }
        let phone = await Phone(home: home)
        let files = ["a.txt", "b.txt"].map { "d6:lengthi10e4:pathl5:\($0)ee" }.joined()
        let hash = String(repeating: "x", count: 20)
        let content = "d4:infod5:filesl\(files)e4:name4:Test12:piece lengthi16384e6:pieces20:\(hash)ee"
        let torrent = TorrentSource.file(Data(content.utf8).base64EncodedString())
        let preview = try await phone.engine.inspect(torrent)
        #expect(preview.name == "Test")
        #expect(preview.files.map(\.path) == ["a.txt", "b.txt"])

        let settings = try #require(phone.model.settings)
        let form = AddForm(engine: phone.engine, settings: settings)
        let file = home.appending(path: "x.torrent")
        try Data(content.utf8).write(to: file)
        form.add(files: [file])
        try await until("the files") { form.torrents.first?.progress == .ready }
        form.torrents[0].files.toggle(form.torrents[0].files.rows[0].id)
        form.startsPaused = true
        let result = await form.submit()
        let id = try #require(result.added.first, "\(form.error ?? "")")
        #expect(try await phone.engine.details(of: id).torrent?.files.map(\.selected) == [false, true])
        try await phone.engine.selectFiles(id, [0])
        #expect(try await phone.engine.details(of: id).torrent?.files.map(\.selected) == [true, false])
    }

    @Test func errorPagesAreNotPieces() async throws {
        defer { finish() }
        let phone = await Phone(home: home)
        for path in ["/error-403.bin", "/no-range.bin", "/nothing"] {
            await phone.downloader.fetch([
                PieceOrder(download: 1, url: address + path, headers: [("Range", "bytes=0-9")], length: 10)
            ])
        }
        try await phone.hasFetchedEverything()
        await phone.downloader.stop()
        #expect(phone.inbox.pieces().isEmpty)
    }
}

struct PieceTests {
    @Test func aChangedFileIsRefusedRatherThanSentAgain() {
        #expect(PieceOrder.header("If-Range", "\"abc\"") == ("If-Match", "\"abc\""))
        let date = "Wed, 01 Jan 2025 00:00:00 GMT"
        #expect(PieceOrder.header("if-range", date) == ("If-Unmodified-Since", date))
        #expect(PieceOrder.header("Accept", "*/*") == ("Accept", "*/*"))
    }

    @Test func theInboxSurvivesARestart() throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: folder) }
        let file = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        try Data("abc".utf8).write(to: file)
        let headers = ["ETag": "x", "set-cookie": "secret"]
        try PieceInbox(folder: folder).store(file, of: 7, status: 206, headers: headers)
        // Interrupted before it was described.
        try Data().write(to: folder.appending(path: "incomplete"))

        let inbox = PieceInbox(folder: folder)
        let pieces = inbox.pieces()
        #expect(pieces.map(\.download) == [7])
        #expect(pieces.first?.headers == ["ETag": "x"])
        #expect(try Data(contentsOf: #require(pieces.first).file) == Data("abc".utf8))
        inbox.remove(try #require(pieces.first))
        #expect(inbox.pieces().isEmpty)
        inbox.clear()
        #expect(!FileManager.default.fileExists(atPath: folder.path))
    }

    @Test func theSizeOfPiecesFollowsTheLargestFile() {
        func size(_ total: UInt64, _ state: DownloadState = .downloading, resumable: Bool? = true) -> UInt64 {
            let download = Download(
                id: 1, url: "", filename: "", directory: "", state: state, total: total, resumable: resumable)
            return HandOverCoordinator.pieceSize(for: [download])
        }
        #expect(size(1_000_000) == 4 << 20)
        #expect(size(5 << 30) == 40 << 20)
        #expect(size(1 << 40) == 256 << 20)
        #expect(size(5 << 30, .paused) == 4 << 20)
        #expect(size(5 << 30, resumable: nil) == 4 << 20)
        #expect(HandOverCoordinator.pieceSize(for: []) == 4 << 20)
    }
}
