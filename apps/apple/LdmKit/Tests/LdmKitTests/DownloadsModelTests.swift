import Foundation
import Testing

@testable import LdmKit

@MainActor
struct DownloadsModelTests {
    let engine = FakeEngine()
    let model: DownloadsModel

    init() {
        model = DownloadsModel(engine: engine)
        // On a busy machine, the usual time can be over before a test has undone anything.
        model.timeToUndo = .seconds(600)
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

    /// Whatever they show, they draw it in one frame.
    @Test func allBeatsFallTogether() async throws {
        let clock = ContinuousClock()
        var distances: [Duration] = []
        // A beat can fall between them, and a busy machine can hold one up.
        for _ in 1...5 {
            async let first: Void = Beat.next()
            try await Task.sleep(for: .milliseconds(20))
            async let second: Void = Beat.next()
            await first
            let time = clock.now
            await second
            distances.append(clock.now - time)
            if distances.last! < .milliseconds(100) { return }
        }
        Issue.record("\(distances)")
    }

    @Test func aStateChangeIsDrawnAtOnceAndOutdatesProgress() async throws {
        show(download(1, .downloading))
        model.receive(.updated(download(1, .downloading, downloaded: 50)))
        model.receive(.updated(download(1, .completed, downloaded: 100)))
        #expect(model.list[1]?.state == .completed)
        try await Task.sleep(for: Beat.interval * 2)
        #expect(model.list[1]?.state == .completed)
        #expect(model.list[1]?.download.downloaded == 100)
    }

    @Test func nothingIsDrawnWhileNobodyLooks() async throws {
        show(download(1, .downloading))
        model.isOnScreen = false
        model.receive(.updated(download(1, .downloading, downloaded: 50)))
        try await Task.sleep(for: Beat.interval * 2)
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

    @Test func asksBeforeDataIsLostForGood() async throws {
        show(download(1, .downloading, downloaded: 5), download(2, .queued), download(3, .failed, downloaded: 5))
        model.perform(.cancel, on: [2])
        #expect(await eventually { engine.calls == ["cancel 2"] })
        #expect(model.confirmation == nil)

        model.perform(.cancel, on: [1])
        #expect(try #require(model.confirmation).message.contains("“1.iso”"))
        #expect(engine.calls.count == 1)
        model.confirmation?.run()
        #expect(await eventually { engine.calls.last == "cancel 1" })

        model.confirmation = nil
        model.startOver(3)
        #expect(try #require(model.confirmation).goOn == "Start Over")
        model.confirmation?.run()
        #expect(await eventually { engine.calls.suffix(2) == ["cancel 3", "resume 3"] })
    }

    @Test func removingCanBeUndone() async {
        show(download(1, .downloading, downloaded: 5), download(2, .completed), download(3, .queued))
        model.perform(.remove, on: [1, 2])
        #expect(model.list.visible.map(\.id) == [3])
        #expect(model.removal?.title == "2 downloads removed")
        #expect(await eventually { engine.calls == ["pause 1"] })
        // The engine goes on telling about it.
        model.receive(.updated(download(1, .paused, downloaded: 5)))
        #expect(model.list.visible.map(\.id) == [3])
        #expect(model.targets(of: .remove, in: [1, 2, 3]).map(\.id) == [3])

        model.undoRemoval()
        #expect(model.list.visible.map(\.id) == [3, 2, 1])
        #expect(model.removal == nil)
        #expect(await eventually { engine.calls == ["pause 1", "resume 1"] })
        model.commitRemoval()
        #expect(engine.calls.count == 2)
    }

    @Test func undoLeavesWhatWasWaitingInTheQueueWithItsTime() async {
        var planned = download(1, .queued)
        planned.startAt = Date(timeIntervalSince1970: 4_000_000_000)
        show(planned, download(2, .queued))
        model.perform(.remove, on: [1, 2])
        #expect(await eventually { engine.calls.count == 2 })
        model.undoRemoval()
        #expect(await eventually { engine.calls.count == 6 })
        let starts = engine.calls.suffix(4)
        #expect(starts.last { $0.hasPrefix("start 1") } == "start 1 4000000000")
        // The engine leaves it paused without a time to come.
        #expect(starts.first { $0.hasPrefix("start 2") } != "start 2 now")
        #expect(starts.last { $0.hasPrefix("start 2") } == "start 2 now")
    }

    @Test func removingIsFinalAfterAWhile() async {
        model.timeToUndo = .milliseconds(50)
        show(download(1, .completed), download(2, .completed))
        model.perform(.remove, on: [1])
        #expect(await eventually { model.removal == nil })
        #expect(engine.calls == ["remove 1"])
        #expect(model.list[1] == nil)
        // The engine confirms.
        model.receive(.removed(1))
        #expect(model.list.items.map(\.id) == [2])
    }

    @Test func theNextRemovalMakesTheFirstOneFinal() async throws {
        model.timeToUndo = .milliseconds(200)
        show(download(1, .completed), download(2, .failed, downloaded: 3), download(3, .paused))
        model.perform(.remove, on: [1])
        try await Task.sleep(for: .milliseconds(120))
        model.clearFinished()
        #expect(engine.calls == ["remove 1"])
        #expect(model.removal?.title == "“2.iso” removed")
        // The timer of the first one must not end the second.
        try await Task.sleep(for: .milliseconds(120))
        #expect(model.removal != nil)
        model.undoRemoval()
        #expect(model.list.items.map(\.id) == [3, 2])
        #expect(engine.calls == ["remove 1"])
    }

    @Test func clearingRemovesOnlyWhatIsVisible() {
        show(download(1, .completed, name: "a"), download(2, .completed, name: "b"), download(3, .paused, name: "b"))
        model.list.search = "b"
        model.clearFinished()
        #expect(model.removal?.ids == [2])
    }

    @Test func filesGoToTheTrashWhereThereIsOne() throws {
        let file = FileManager.default.temporaryDirectory.appending(path: "ldm-\(UUID().uuidString)")
        try Data().write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        let folder = file.deletingLastPathComponent().path
        show(
            download(1, .completed, name: file.lastPathComponent, folder: folder), download(2, .completed),
            download(3, .downloading))
        var trashed: [URL] = []
        model.moveToTrash = { trashed.append($0) }
        model.perform(.removeWithFile, on: [1, 2, 3])
        #expect(model.removal?.title == "2 files moved to the Trash")
        #expect(trashed.isEmpty)
        model.commitRemoval()
        #expect(Set(engine.calls) == ["remove 1", "remove 2"])
        #expect(trashed.map(\.path) == [file.path])

        model.moveToTrash = { _ in throw EngineError("no") }
        show(download(1, .completed, name: file.lastPathComponent, folder: folder))
        model.perform(.removeWithFile, on: [1])
        model.commitRemoval()
        #expect(model.notice?.contains(file.lastPathComponent) == true)
    }

    @Test func withoutATrashTheEngineDeletesFiles() {
        show(download(1, .completed))
        model.perform(.removeWithFile, on: [1])
        #expect(model.removal?.title == "“1.iso” deleted")
        model.commitRemoval()
        #expect(engine.calls == ["remove 1 with file"])
    }

    @Test func prioritiesGoUpAndDown() async {
        show(download(1, .queued), download(2, .downloading, priority: .high), download(3, .completed))
        model.raisePriority(of: [1, 2, 3])
        #expect(await eventually { engine.calls == ["priority 1 high"] })
        model.setPriority(.low, for: [1, 2, 3])
        #expect(await eventually { engine.calls.count == 3 })
        #expect(engine.calls.suffix(2) == ["priority 2 low", "priority 1 low"])
        model.receive(.updated(download(1, .queued, priority: .low)))
        #expect(model.list[1]?.priority == .low)
        model.lowerPriority(of: [1])
        #expect(engine.calls.count == 3)
    }

    @Test func filesMoveAndFailedOnesGoOnThere() async {
        show(download(1, .completed), download(2, .failed), download(3, .queued, folder: "/other"))
        model.move([1, 3], to: "/other")
        #expect(await eventually { engine.calls == ["relocate 1 /other"] })
        model.move([2], to: "/other", retries: true)
        #expect(await eventually { engine.calls.suffix(2) == ["relocate 2 /other", "resume 2"] })
        engine.refusals = ["relocate 2 /full": "The drive is full"]
        model.move([2], to: "/full", retries: true)
        #expect(await eventually { model.notice == "The drive is full" })
        #expect(engine.calls.last == "relocate 2 /full")
    }

    @Test func statisticsAreAskedForOnlyIfSomebodyNeedsThem() async throws {
        engine.currentStatistics = Statistics(speed: 7)
        show(download(1, .paused))
        let watching = Task { await model.watch() }
        defer { watching.cancel() }
        try await Task.sleep(for: .milliseconds(100))
        #expect(engine.calls.isEmpty)
        model.showsStatistics = true
        #expect(await eventually { model.statistics.speed == 7 })
        model.showsStatistics = false
        model.receive(.updated(download(1, .downloading)))
        engine.currentStatistics.speed = 8
        #expect(await eventually { model.statistics.speed == 8 })
        #expect(model.workload.running == 1)
        #expect(await eventually { model.shortage == nil })
    }

    @Test func knowsWhatOthersHaveAdded() async {
        var own: [DownloadID] = []
        var elsewhere: [DownloadID] = []
        model.appeared = { id, isOwn in if isOwn { own.append(id) } else { elsewhere.append(id) } }
        model.timeToAnswer = .milliseconds(50)
        show(download(1, .paused), download(3, .paused))
        // The event is quicker than the answer.
        model.receive(.added(download(4, .queued)))
        model.added(4)
        model.receive(.updated(download(4, .downloading)))
        model.receive(.added(download(5, .queued)))
        #expect(await eventually { elsewhere == [3, 5] })
        #expect(own == [4])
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

    @Test func offersAddUp() throws {
        #expect(model.openLinks(in: "x https://a.test/1", otherwise: "none"))
        model.open(Offer(links: ["https://a.test/1", "https://a.test/2"]))
        #expect(model.takeOffer()?.links == ["https://a.test/1", "https://a.test/2"])
        #expect(model.takeOffer() == nil)
        #expect(!model.openLinks(in: "x", otherwise: "This is not a link"))
        #expect(model.notice == "This is not a link")
        #expect(model.offer == nil)

        let file = FileManager.default.temporaryDirectory.appending(path: "\(UUID().uuidString).torrent")
        defer { try? FileManager.default.removeItem(at: file) }
        try Data("d4:infoe".utf8).write(to: file)
        #expect(model.open([file, URL(string: "magnet:?xt=urn:btih:abcdef")!, URL(string: "mailto:x")!]))
        let offer = try #require(model.takeOffer())
        #expect(offer.torrents.map(\.base64) == ["ZDQ6aW5mb2U="])
        #expect(offer.links == ["magnet:?xt=urn:btih:abcdef"])
        try Data("<html>".utf8).write(to: file)
        #expect(!model.open([file]))
        #expect(model.notice?.hasSuffix("is not a torrent file") == true)
    }
}

@MainActor
struct DetailsModelTests {
    let engine = FakeEngine()
    let downloads: DownloadsModel
    let model: DetailsModel

    init() {
        downloads = DownloadsModel(engine: engine)
        downloads.receive(.snapshot([download(1, .downloading, downloaded: 5)], engine.settings))
        model = DetailsModel(downloads: downloads)
    }

    @Test func followsOneDownload() async throws {
        engine.currentDetails = DownloadDetails(
            map: [100, 0], speedHistory: [1, 2], averageSpeed: 3, torrent: TorrentDetails(files: film))
        let following = Task { await model.follow(1) }
        #expect(await eventually { model.map != nil })
        #expect(model.speed?.received.count == 2)
        #expect(model.files?.count == 4)
        following.cancel()
        let other = Task { await model.follow(2) }
        #expect(await eventually { model.map == nil && model.files == nil })
        other.cancel()
    }

    @Test func partsWithoutContentAreLeftOut() {
        model.show(DownloadDetails(map: [100, 100], speedHistory: [0, 0]), of: download(1, .completed), limitOfAll: 0)
        #expect(model.map == nil && model.speed == nil && model.sources.isEmpty && model.files == nil)
        model.show(DownloadDetails(map: [50]), of: download(1, .downloading, total: nil), limitOfAll: 0)
        #expect(model.map == nil)
    }

    @Test func theLowestLimitCounts() {
        var limited = download(1, .downloading)
        limited.speedLimit = 5_000
        model.show(DownloadDetails(speedHistory: [4_000]), of: limited, limitOfAll: 4_500)
        #expect(model.speed?.limit == 4_500)
        limited.state = .paused
        model.show(DownloadDetails(speedHistory: [4_000]), of: limited, limitOfAll: 4_500)
        #expect(model.speed?.limit == nil)
        #expect(model.speed?.isLive == false)
    }

    @Test func checkMarksReachTheEngineTogether() async throws {
        engine.currentDetails = DownloadDetails(torrent: TorrentDetails(files: film))
        let following = Task { await model.follow(1) }
        defer { following.cancel() }
        #expect(await eventually { model.files != nil })
        for name in ["Part 2.mkv", "Part 10.mkv"] {
            model.toggle(try #require(model.files?.rows.first { $0.node.name == name }).id)
        }
        #expect(await eventually { engine.calls.contains("files 1 [1]") })
        #expect(!engine.calls.contains("files 1 [0, 1]"))
        engine.refusals = ["files 1 [1, 2]": "no"]
        model.toggle(try #require(model.files?.rows.first { $0.node.name == "Part 2.mkv" }).id)
        #expect(await eventually { downloads.notice == "no" })
        #expect(await eventually { model.files?.chosen == [0, 1, 2] })
    }

    @Test func sourcesExplainThemselves() {
        let sources = SourceSummary.all([
            Source(host: "a.test", state: .active, connections: 3, speed: 2_000, downloaded: 300),
            Source(host: "b.test", role: .mirror, state: .active, connections: 1, downloaded: 1),
            Source(host: "c.test", role: .mirror, state: .failed, note: "the file is a different one"),
            Source(host: "d.test", role: .proxy), Source(host: ""),
        ])
        let plain = sources.map { $0.description.replacing("\u{a0}", with: " ") }
        #expect(
            plain == [
                "Original server · 3 connections", "Mirror · 1 connection", "Mirror · The file is a different one",
                "Proxy · Not needed so far",
            ])
        #expect(sources.map(\.hasTrouble) == [false, false, true, false])
        #expect(sources[2].share == nil)
        #expect(Format.percent(sources[1].share!).hasPrefix("under"))
        #expect(SourceSummary.all([Source(host: "a.test", state: .active, downloaded: 9)])[0].share == nil)
    }

    @Test func factsLeaveOutWhatIsUnknown() {
        var info = download(1, .downloading)
        info.resumable = false
        info.createdAt = Date(timeIntervalSince1970: 1_797_847_200)
        #expect(Fact.about(info, model).map(\.title) == ["Address", "Added", "Can Be Resumed"])
        info.url = "https://ada:secret@a.test/1"
        #expect(Fact.about(info, model)[0].value == "https://ada:•••@a.test/1")
        #expect(Fact.about(info, model)[0].copy == info.url)
        info.state = .completed
        info.isVerified = true
        info.finishedAt = info.createdAt
        model.show(
            DownloadDetails(
                averageSpeed: 1_000, activeSeconds: 90, checksum: "sha256:abc",
                torrent: TorrentDetails(infoHash: "ff", trackers: ["udp://a", "udp://b"])),
            of: info, limitOfAll: 0)
        let facts = Fact.about(info, model)
        #expect(
            facts.map(\.title) == [
                "Address", "Added", "Finished", "Time Taken", "SHA-256 Checksum · Verified", "Info Hash", "Trackers",
            ])
        #expect(facts[3].value.replacing("\u{a0}", with: " ") == "1 min 30 s with 1.0 kB/s on average")
    }

    @Test func headlines() {
        var info = download(1, .downloading, downloaded: 47, priority: .high)
        info.text = DisplayText(status: "Downloading", size: "47 B of 100 B")
        #expect(info.statusLine == "Downloading · High priority")
        #expect(info.amountLine == "47 B of 100 B · 47\u{a0}%")
        info.state = .failed
        info.text.status = "Failed: no (os error 1)"
        #expect(info.statusLine == "Failed")
        #expect(info.amountLine == "47 B of 100 B")
    }
}

@MainActor
struct BrowserHintTests {
    @Test func disappearsOnceTheUserKnows() {
        let memory = ForgetfulDefaults()
        let hint = BrowserHint(memory: memory)
        // There before the first start, which proves nothing.
        hint.addedElsewhere(3)
        #expect(hint.isNeeded)
        hint.remember(4)
        hint.addedElsewhere(4)
        #expect(hint.isNeeded)
        // Came while the app was closed.
        BrowserHint(memory: memory).addedElsewhere(5)
        #expect(!BrowserHint(memory: memory).isNeeded)
    }
}
