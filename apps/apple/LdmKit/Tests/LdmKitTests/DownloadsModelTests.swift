import Foundation
import Testing

@testable import LdmKit

@MainActor
struct DownloadsModelTests {
    let engine = FakeEngine()
    let model: DownloadsModel

    init() {
        model = DownloadsModel(engine: engine)
    }

    private func show(_ downloads: Download...) {
        model.receive(.snapshot(downloads, engine.settings))
    }

    @Test func followsTheConnection() {
        #expect(model.connection == .starting)
        model.receive(.lost("Reconnecting…"))
        #expect(
            model.connection
                == .lost(title: "Cannot Reach the Download Engine", details: "Reconnecting…", action: "Try Again"))
        show(download(1, .paused))
        #expect(model.connection == .connected)
        model.receive(.stopped)
        guard case .lost(_, _, let action) = model.connection else { return #expect(Bool(false)) }
        #expect(action == "Start Again")
        #expect(!model.list.isEmpty)
    }

    @Test func progressIsDrawnTogetherAndLate() async {
        show(download(1, .downloading), download(2, .downloading))
        for bytes in 1...50 {
            model.receive(.updated(download(1, .downloading, downloaded: UInt64(bytes))))
            model.receive(.updated(download(2, .downloading, downloaded: UInt64(bytes))))
        }
        #expect(model.list[1]?.download.downloaded == 0)
        #expect(await eventually { model.list[1]?.download.downloaded == 50 })
        #expect(model.list[2]?.download.downloaded == 50)
    }

    @Test func aStateChangeIsDrawnAtOnceAndOutdatesProgress() async throws {
        show(download(1, .downloading))
        model.receive(.updated(download(1, .downloading, downloaded: 50)))
        model.receive(.updated(download(1, .completed, downloaded: 100)))
        #expect(model.list[1]?.state == .completed)
        try await Task.sleep(for: DownloadsModel.progressInterval * 2)
        #expect(model.list[1]?.state == .completed)
        #expect(model.list[1]?.download.downloaded == 100)
    }

    @Test func nothingIsDrawnWhileNobodyLooks() async throws {
        show(download(1, .downloading))
        model.isOnScreen = false
        model.receive(.updated(download(1, .downloading, downloaded: 50)))
        try await Task.sleep(for: DownloadsModel.progressInterval * 2)
        #expect(model.list[1]?.download.downloaded == 0)
        model.isOnScreen = true
        #expect(model.list[1]?.download.downloaded == 50)
        model.receive(.updated(download(1, .downloading, downloaded: 60)))
        #expect(await eventually { model.list[1]?.download.downloaded == 60 })
    }

    @Test func actionsReachOnlyWhatTheyFit() async {
        show(download(1, .paused), download(2, .downloading), download(3, .failed), download(4, .completed))
        model.perform(.pause, on: [1, 2, 3, 4, 9])
        #expect(await eventually { engine.calls == ["pause 2"] })
        model.perform(.resume, on: [1, 2, 3, 4])
        #expect(await eventually { engine.calls == ["pause 2", "resume 1", "resume 3"] })
        model.setSpeedLimit(5_000, for: [2, 4])
        #expect(await eventually { engine.calls.last == "limit 2 to 5000" })
        #expect(model.confirmation == nil)
    }

    @Test func asksBeforeDataIsLost() async throws {
        show(
            download(1, .downloading, downloaded: 5), download(2, .queued), download(3, .completed),
            download(4, .failed))
        model.perform(.cancel, on: [2])
        #expect(await eventually { engine.calls == ["cancel 2"] })
        model.perform(.remove, on: [3, 4])
        #expect(await eventually { engine.calls == ["cancel 2", "remove 4", "remove 3"] })
        #expect(model.confirmation == nil)

        model.perform(.cancel, on: [1])
        #expect(try #require(model.confirmation).message.contains("“1.iso”"))
        #expect(engine.calls.count == 3)
        model.confirmation?.run()
        #expect(await eventually { engine.calls.last == "cancel 1" })

        model.confirmation = nil
        model.perform(.remove, on: [1, 3])
        #expect(try #require(model.confirmation).title == "Remove 2 Downloads?")

        model.perform(.deleteFile, on: [3])
        #expect(try #require(model.confirmation).goOn == "Delete")
        model.confirmation?.run()
        #expect(await eventually { engine.calls.last == "remove 3 with file" })
    }

    @Test func clearingAsksOnlyIfSomethingCouldBeContinued() async {
        show(download(1, .failed), download(2, .completed))
        model.clearFinished()
        #expect(await eventually { engine.calls == ["clear"] })
        model.receive(.updated(download(1, .failed, downloaded: 5)))
        model.list.upsert(download(1, .failed, downloaded: 5))
        model.clearFinished()
        #expect(model.confirmation != nil)
        #expect(engine.calls.count == 1)
    }

    @Test func filesGoToTheTrashWhereThereIsOne() async throws {
        let file = FileManager.default.temporaryDirectory.appending(path: "ldm-\(UUID().uuidString)")
        try Data().write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        var info = download(1, .completed, name: file.lastPathComponent)
        info.directory = file.deletingLastPathComponent().path
        show(info, download(2, .completed))
        var trashed: [URL] = []
        model.moveToTrash = { trashed += $0 }
        model.perform(.deleteFile, on: [1, 2])
        #expect(await eventually { engine.calls == ["remove 2", "remove 1"] })
        #expect(trashed.map(\.path) == [file.path])

        model.moveToTrash = { _ in throw EngineError("no") }
        show(info)
        model.perform(.deleteFile, on: [1])
        #expect(await eventually { model.notice != nil })
        #expect(engine.calls.count == 2)
    }

    @Test func oneFailureDoesNotStopTheOthers() async {
        show(download(1, .paused), download(2, .paused))
        engine.refusals = ["resume 1": "Not possible"]
        model.perform(.resume, on: [1, 2])
        #expect(await eventually { model.notice == "Not possible" })
        #expect(engine.calls == ["resume 1", "resume 2"])
    }

    @Test func revealsADownloadOnceItIsThere() {
        show(download(1, .completed))
        model.list.filter = .finished
        model.list.search = "1"
        model.reveal(2)
        #expect(model.revealed == nil)
        model.receive(.added(download(2, .queued)))
        #expect(model.revealed == 2)
        #expect(model.list.visible.map(\.id) == [2, 1])
        model.hasRevealed()
        model.receive(.added(download(3, .queued)))
        #expect(model.revealed == nil)
    }

    @Test func offeredLinksAddUp() {
        #expect(model.offerLinks(in: "x https://a.test/1", otherwise: "none"))
        model.offer(["https://a.test/1", "https://a.test/2"])
        #expect(model.takeOfferedLinks() == ["https://a.test/1", "https://a.test/2"])
        #expect(model.takeOfferedLinks() == nil)
        #expect(!model.offerLinks(in: "x", otherwise: "This is not a web link"))
        #expect(model.notice == "This is not a web link")
        #expect(model.offeredLinks == nil)
    }
}
