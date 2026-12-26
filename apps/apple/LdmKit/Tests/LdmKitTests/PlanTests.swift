import Foundation
import Testing

@testable import LdmKit

struct TimeWindowTests {
    @Test func daysCountFromMonday() {
        var window = TimeWindow(days: 0b000_0001)
        #expect(window[weekday: 2] && !window[weekday: 1])
        window[weekday: 1] = true
        #expect(window.days == 0b100_0001)
        window[weekday: 1] = false
        window[weekday: 2] = false
        #expect(window.days == 0b000_0001, "a window needs a day")
        var calendar = Calendar(identifier: .gregorian)
        calendar.firstWeekday = 7
        #expect(TimeWindow.weekdays(calendar) == [7, 1, 2, 3, 4, 5, 6])
    }

    @Test(arguments: [0, 60, 1439])
    func timesSurviveThePicker(_ minute: Int) {
        #expect(TimeWindow.minute(of: TimeWindow.date(ofMinute: minute)) == minute)
    }

    @Test func whatIsNotObviousIsSaid() {
        #expect(TimeWindow(from: 60, to: 420).hint == nil)
        #expect(TimeWindow(from: 1320, to: 420).hint == "Ends on the next day")
        #expect(TimeWindow(from: 60, to: 60).hint == "The whole day")
    }

    @Test func laterMeansTonight() throws {
        let calendar = Calendar.current
        let evening = calendar.date(from: DateComponents(year: 2026, month: 12, day: 26, hour: 22))!
        let start = StartTime.suggestion(now: evening)
        #expect(
            calendar.dateComponents([.day, .hour, .minute], from: start) == DateComponents(day: 27, hour: 1, minute: 0))
    }
}

struct BannerTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func banners(_ status: EngineStatus, hasWaiting: Bool = true, isBusy: Bool = true) -> [String] {
        let settings = EngineSettings(downloadDirectory: "/downloads")
        return PlanBanner.all(status, settings, hasWaiting: hasWaiting, isBusy: isBusy)
            .map { $0.text(at: now).replacing("\u{a0}", with: " ") }
    }

    @Test func tellWhyNothingRuns() {
        let status = EngineStatus(waitsUntil: now + 3600)
        #expect(banners(status) == ["Downloads wait until \(Format.moment(now + 3600, now: now))"])
        #expect(banners(status, hasWaiting: false).isEmpty)
        #expect(banners(EngineStatus(isSlow: true)) == ["Slow mode: 1.0 MB/s at most"])
        #expect(banners(EngineStatus(isSlow: true), isBusy: false).isEmpty)
    }

    @Test func countDown() {
        #expect(banners(EngineStatus(whenDone: .shutDown, whenDoneAt: now + 42.4)) == ["Shuts down in 43 seconds"])
        #expect(banners(EngineStatus(whenDone: .sleep, whenDoneAt: now + 1)) == ["Goes to sleep in 1 second"])
        #expect(banners(EngineStatus(whenDone: .sleep, whenDoneAt: now - 1)) == ["Goes to sleep now"])
        #expect(banners(EngineStatus(whenDone: .shutDown)) == ["Shuts down when everything is done"])
        #expect(banners(EngineStatus(whenDone: .shutDown), hasWaiting: false, isBusy: false).isEmpty)
    }
}

@MainActor
struct PlanModelTests {
    let engine = FakeEngine()
    let model: DownloadsModel

    init() {
        model = DownloadsModel(engine: engine)
    }

    private func planned(_ id: DownloadID) -> Download {
        var download = download(id, .queued)
        download.startAt = Date(timeIntervalSince1970: 1_800_000_000)
        return download
    }

    @Test func severalKeepTheirOrderInTheQueue() async {
        model.receive(.snapshot([1, 2, 3].map { download($0, .queued) } + [planned(4)], engine.settings))
        model.move([2, 3, 4], to: .earlier)
        #expect(await eventually { engine.calls == ["move 2 earlier", "move 3 earlier"] })
        model.move([1, 2], to: .first)
        #expect(await eventually { engine.calls.suffix(2) == ["move 2 first", "move 1 first"] })
    }

    @Test func plansCanBeMadeAndBroughtForward() async {
        model.receive(
            .snapshot(
                [download(1, .queued), planned(2), download(3, .downloading)], engine.settings,
                EngineStatus(waitsUntil: .now + 60)))
        #expect(model.list.hasWaiting)
        #expect(model.banners.map(\.id) == ["waiting"])
        model.startWaiting()
        #expect(await eventually { engine.calls == ["resume 1"] })
        // Also a running one, which goes back into the queue.
        model.setStart(of: [1, 2, 3], at: Date(timeIntervalSince1970: 9))
        #expect(await eventually { engine.calls.suffix(3) == ["start 1 9", "start 2 9", "start 3 9"] })
        model.setStart(of: [2], at: nil)
        #expect(await eventually { engine.calls.last == "start 2 now" })
        model.receive(.updated(planned(1)))
        #expect(!model.list.hasWaiting && model.banners.isEmpty)
    }

    @Test func slowModeAndWhatComesAfter() async {
        model.receive(.snapshot([download(1, .downloading)], engine.settings))
        #expect(model.currentLimit == 0)
        model.isSlowNow = true
        #expect(await eventually { engine.settings.slowNow })
        model.receive(.settings(engine.settings))
        model.receive(.status(EngineStatus(isSlow: true)))
        #expect(model.currentLimit == 1_000_000)
        #expect(model.banners == [.slow(limit: 1_000_000, canTurnOff: true)])
        model[whenDone: .sleep] = true
        #expect(await eventually { engine.calls.last == "then sleep" })
        model.receive(.status(EngineStatus(whenDone: .sleep)))
        #expect(model[whenDone: .sleep] && !model[whenDone: .nothing])
        model.receive(.lost("Gone"))
        #expect(model.banners.isEmpty)
    }

    @Test func linksCanBeRenewed() async throws {
        model.receive(.snapshot([download(1, .failed)], engine.settings))
        model.awaitLink(1, true)
        #expect(await eventually { engine.calls == ["await 1 true"] })
        try await model.renew(1, with: "https://a.test/new")
        engine.refusals = ["relocate 1 x": "There is another one"]
        await #expect(throws: EngineError("There is another one")) { try await model.rename(1, to: "x") }
        #expect(model.notice == nil)
    }

    @Test func aPageInPlaceOfAFileLeadsToTheAddDialog() {
        var page = download(1, .completed)
        page.isPage = true
        model.receive(.snapshot([page], engine.settings))
        #expect(!model.targets(of: .lookForVideo, in: [1]).isEmpty)
        model.lookForVideo(1)
        #expect(model.takeOffer() == Offer(links: [page.url], areVideos: true))
    }
}

struct ActionTests {
    @Test func onlyWhatTheEngineCanDoIsOffered() {
        var archive = download(1, .completed, name: "photos.TAR.GZ")
        #expect(DownloadAction.unpack.isPossible(for: archive))
        archive.unpacked = "/downloads/photos"
        #expect(!DownloadAction.unpack.isPossible(for: archive))
        #expect(DownloadAction.openUnpacked.isPossible(for: archive))
        for name in ["old.rar", "disk.iso", "letter.docx"] {
            #expect(!DownloadAction.unpack.isPossible(for: download(1, .completed, name: name)), "\(name)")
        }
        var video = download(2, .downloading, name: "clip.mp4")
        #expect(DownloadAction.rename.isPossible(for: video))
        video.kind = .media
        #expect(!DownloadAction.rename.isPossible(for: video))
        #expect(!DownloadAction.renewLink.isPossible(for: download(3, .completed)))
    }
}

@MainActor
struct CategoryFilterTests {
    let list = DownloadList()

    private func file(_ id: DownloadID, _ category: String?, _ state: DownloadState = .completed) -> Download {
        var download = download(id, state)
        download.category = category
        return download
    }

    @Test func onlyThoseWithDownloadsAreOffered() {
        list.replaceAll([file(1, "video"), file(2, "archive", .paused), file(3, nil)])
        #expect(list.categories == ["video", "archive"])
        list.category = "archive"
        #expect(list.visible.map(\.id) == [2])
        list.filter = .finished
        #expect(list.visible.isEmpty)
        list.filter = .all
        list.upsert(file(4, "archive"))
        #expect(list.visible.map(\.id) == [4, 2])
        list.remove([2, 4])
        #expect(list.category == nil)
        #expect(list.visible.map(\.id) == [3, 1])
    }
}
