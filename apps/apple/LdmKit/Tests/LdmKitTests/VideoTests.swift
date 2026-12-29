import Foundation
import Testing

@testable import LdmKit

@MainActor
struct VideoTests {
    let engine = FakeEngine()

    private func draft(_ settings: MediaSettings = MediaSettings()) async -> VideoDraft {
        let draft = VideoDraft(link: "https://video.test/1", engine: engine, settings: settings)
        draft.programs.pause = .milliseconds(5)
        await draft.look()
        return draft
    }

    private func media(_ draft: VideoDraft) -> MediaRequest? { draft.items(AddRequest(url: "")).first?.request.media }

    @Test func theChoicesNameTheirSize() async {
        let draft = await draft()
        #expect(draft.facts == "Ada · VideoTest · 10:35")
        #expect(
            draft.qualities.map(draft.title).map { $0.replacing("\u{a0}", with: " ") } == [
                "Best", "2160p60 HDR · 1.3 GB", "1080p · 310 MB", "480p", "Sound only · 10 MB",
                "Sound only as MP3",
            ])
        #expect(draft.quality == .best)
        #expect(media(draft) == MediaRequest())
        draft.quality = .height(1080)
        draft.playsEverywhere = true
        draft.subtitles = ["bn", "de"]
        #expect(draft.subtitleSummary == "Bangla and de")
        #expect(media(draft) == MediaRequest(format: .compatible, maxHeight: 1080, subtitles: ["bn", "de"]))
        draft.quality = .mp3
        #expect(media(draft) == MediaRequest(format: .mp3))
    }

    @Test func theSettingsDecideWhatIsChosenFirst() async {
        #expect(await draft(MediaSettings(maxHeight: 1440)).quality == .height(1080))
        #expect(await draft(MediaSettings(maxHeight: 240)).quality == .height(480))
        #expect(await draft(MediaSettings(format: .audio)).quality == .sound)
        let small = await draft(MediaSettings(format: .compatible, maxHeight: 4320, subtitles: ["en", "fr"]))
        #expect(small.quality == .best && small.playsEverywhere)
        #expect(small.subtitles == ["en-GB"])
        #expect(media(small)?.maxHeight == nil)
    }

    @Test func whereThereIsOnlySoundThereIsNoPicture() async {
        engine.media = .success(MediaPreview(url: "https://video.test/s", title: "Song", isLive: true))
        let draft = await draft()
        #expect(draft.qualities == [.sound, .mp3])
        #expect(draft.quality == .sound)
        #expect(draft.facts == "Live now")
    }

    @Test func aListBecomesSeveralDownloadsInAFolder() async {
        let entries = (1...3).map { MediaEntry(url: "https://video.test/\($0)", title: "Part \($0)") }
        engine.media = .success(MediaPreview(url: "https://video.test/list", title: "Course", entries: entries))
        let form = AddForm(
            engine: engine, settings: engine.settings, offer: Offer(links: ["https://video.test/list"]))
        #expect(await eventually { form.video?.progress == .ready })
        #expect(form.video?.listSummary == "3\u{a0}videos")
        #expect(form.folderHint == "Into a folder named “Course”")
        #expect(!form.takesName)
        form.video?.chooseAll(false)
        #expect(!form.canSubmit)
        form.video?.toggle(2)
        form.video?.toggle(0)
        #expect(form.video?.listSummary == "2 of 3\u{a0}videos")
        #expect(await form.submit().added.count == 2)
        #expect(engine.requests.map(\.url) == ["https://video.test/1", "https://video.test/3"])
        #expect(engine.requests.allSatisfy { $0.folder == "Course" && $0.media == MediaRequest() })
    }

    @Test func whoeverDoesNotWaitIsAskedIfThereAreSeveral() async {
        let entries = (1...3).map { MediaEntry(url: "https://video.test/\($0)", title: "Part \($0)") }
        engine.media = .success(MediaPreview(url: "https://video.test/list", title: "Course", entries: entries))
        engine.delay = .milliseconds(50)
        let form = AddForm(
            engine: engine, settings: engine.settings, offer: Offer(links: ["https://video.test/list"]))
        #expect(await form.submit() == (false, []))
        #expect(engine.requests.isEmpty)
        #expect(form.video?.isList == true && form.canSubmit)
        #expect(await form.submit().added.count == 3)
    }

    @Test func whoeverDoesNotWaitGetsASingleVideo() async {
        engine.delay = .milliseconds(50)
        let form = AddForm(engine: engine, settings: engine.settings, offer: Offer(links: ["https://video.test/1"]))
        #expect(await form.submit().isDone)
        #expect(engine.requests.count == 1)
        #expect(engine.requests.first?.media != nil)
    }

    @Test func aSingleVideoIsLookedUpAtOnce() async {
        let form = AddForm(engine: engine, settings: engine.settings, offer: Offer(links: ["https://video.test/1"]))
        #expect(await eventually { form.video?.progress == .ready })
        #expect(form.takesName && !form.isSingleFile && !form.takesConnections && !form.canUnpack)
        form.filename = "mine"
        form.video?.quality = .sound
        #expect(await form.submit().isDone)
        #expect(engine.requests.map(\.media) == [MediaRequest(format: .audio)])
        #expect(engine.requests.first?.url == clip.url)
        #expect(engine.requests.first?.filename == "mine")
    }

    @Test func severalVideosComeAsTheSettingsSay() async {
        engine.settings.media.maxHeight = 720
        let form = AddForm(
            engine: engine, settings: engine.settings,
            offer: Offer(links: ["https://video.test/1", "https://video.test/2", "https://a.test/x.zip"]))
        #expect(await eventually { form.linkSummary == "3\u{a0}links, 2 to videos" })
        #expect(form.video == nil)
        #expect(form.linkHint == "Videos come as the settings say: Up to 720p")
        #expect(await form.submit().isDone)
        #expect(engine.requests.map(\.media?.maxHeight) == [720, 720, nil])
        #expect(!engine.calls.contains { $0.hasPrefix("media") })
    }

    @Test func aPageIsLookedAtOnlyWhenAsked() async {
        engine.media = .failure(EngineError("There is no video on this page", .noMedia))
        let form = AddForm(engine: engine, settings: engine.settings, offer: Offer(links: ["https://a.test/page"]))
        #expect(await eventually { form.canLookForVideo })
        #expect(form.video == nil)
        form.lookForVideo()
        #expect(await eventually { form.video?.hasNone == true })
        #expect(!form.canLookForVideo)
        // The page itself can still be saved.
        #expect(await form.submit().isDone)
        #expect(engine.requests.map(\.media) == [nil])

        let asked = AddForm(
            engine: engine, settings: engine.settings, offer: Offer(links: ["https://a.test/page"], areVideos: true))
        #expect(await eventually { asked.video?.hasNone == true })
    }

    @Test func phonesSaveThePageAndSayItBefore() async {
        let phone = FakeEngine(.phone)
        let form = AddForm(engine: phone, settings: phone.settings, offer: Offer(links: ["https://video.test/1"]))
        #expect(await eventually { form.linkHint?.hasPrefix("Pages with videos") == true })
        #expect(form.video == nil && !form.canLookForVideo)
        #expect(await form.submit().isDone)
        #expect(phone.requests.map(\.media) == [nil])
    }

    @Test func missingProgramsAreFetchedOnlyWhenAsked() async {
        engine.media = .failure(EngineError("Missing", .needsTools))
        engine.tools = MediaTools(tools: [MediaTool(name: "yt-dlp")], downloadSize: 9_000_000)
        let draft = await draft()
        #expect(draft.progress == .needsPrograms)
        #expect(!draft.canBeAdded)
        #expect(!engine.calls.contains("install"))
        #expect(
            draft.programs.tools?.request
                == "Videos need yt-dlp. It is free and comes from its project on GitHub (9\u{a0}MB).")
        await draft.getPrograms()
        #expect(draft.progress == .ready)
    }

    @Test func aSiteMayNotTellTheSize() async {
        engine.media = .success(
            MediaPreview(url: "https://video.test/1", title: "Clip", qualities: [MediaQuality(height: 0)]))
        let draft = await draft(MediaSettings(maxHeight: 720))
        #expect(draft.quality == .best)
        #expect(draft.qualities == [.best, .sound, .mp3])
    }

    @Test func whatMakesVideosBetterIsOffered() async {
        engine.tools = MediaTools(
            isReady: true,
            tools: [
                MediaTool(name: "yt-dlp", origin: .own, version: "1"),
                MediaTool(name: "FFmpeg", isRequired: false, note: "Without it, videos are blurred"),
            ], downloadSize: 30_000_000)
        let draft = await draft()
        #expect(draft.progress == .ready)
        #expect(draft.programs.tools?.improvement == "FFmpeg is missing. Without it, videos are blurred")
        #expect(draft.programs.tools?.installLabel == "Get It (30\u{a0}MB)")
        await draft.getPrograms()
        #expect(draft.progress == .ready && draft.programs.tools?.improvement == nil)
    }

    @Test func labelsSayWhatIsToBeFetched() {
        var tools = MediaTools(tools: ["a", "b", "c"].map { MediaTool(name: $0) }, downloadSize: 9_000_000)
        #expect(tools.request.hasPrefix("Videos need a, b and c. All are free"))
        #expect(tools.installLabel == "Get Them (9\u{a0}MB)" && tools.improvement == nil)
        tools = MediaTools(isReady: true, tools: [MediaTool(name: "a", origin: .own)], downloadSize: 9_000_000)
        #expect(tools.installLabel == "Update (9\u{a0}MB)" && tools.improvement == nil)
        tools.downloadSize = 0
        #expect(tools.installLabel == nil)
    }

    @Test func aFailedFetchIsExplained() async {
        engine.media = .failure(EngineError("Missing", .needsTools))
        engine.tools = MediaTools()
        engine.refusals = ["install": "No connection"]
        let draft = await draft()
        await draft.getPrograms()
        #expect(draft.progress == .needsPrograms)
        #expect(draft.programs.error == "No connection")
    }

    @Test func settingsKeepTheirParts() {
        var settings = MediaSettings(format: .compatible, maxHeight: 900, subtitles: ["en"])
        #expect(settings.quality == .height(900))
        #expect(settings.qualities.contains(.height(900)))
        settings.quality = .best
        #expect(settings == MediaSettings(format: .compatible, subtitles: ["en"]))
        settings.playsEverywhere = false
        settings.quality = .mp3
        settings.playsEverywhere = true
        #expect(settings.format == .mp3)
    }
}
