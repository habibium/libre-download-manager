import Foundation
import Testing

@testable import LdmDaemon
@testable import LdmKit

/// An engine that pretends: `cargo build -p ldm-demo`.
private let demo = programs?.appending(path: "ldm-demo")

/// Everything that views ask for, about downloads of all kinds and sizes.
@Suite(
    .enabled(if: demo.map { FileManager.default.isExecutableFile(atPath: $0.path) } ?? false),
    .timeLimit(.minutes(1)))
@MainActor
struct DemoTests {
    private func start(_ scene: String, in fixture: Fixture) async throws -> Process {
        let process = Process()
        process.executableURL = demo
        process.arguments = [scene]
        process.environment = ["LDM_STATE_DIR": fixture.paths.stateDirectory]
        process.standardOutput = FileHandle.nullDevice
        try process.run()
        try await until("the socket") { FileManager.default.fileExists(atPath: fixture.paths.socket) }
        return process
    }

    @Test func everythingNewHasAnAnswer() async throws {
        let fixture = try Fixture()
        let process = try await start("everyday", in: fixture)
        defer { kill(process.processIdentifier, SIGKILL) }
        let (engine, model) = fixture.start()
        try await until("the engine answers") { model.connection == .connected }
        let settings = try #require(model.settings)
        #expect(settings == EngineSettings(downloadDirectory: settings.downloadDirectory))

        let form = AddForm(engine: engine, settings: settings, offer: Offer(links: ["https://youtu.be/x"]))
        try await until("the video") { form.video?.progress == .ready }
        #expect(form.video?.qualities.count == 9)
        // The same video is in the list, too.
        async let video = form.submit()
        try await until("the question") { form.adder.question != nil }
        form.adder.answer(again: true)
        #expect(await video.added.count == 1)
        let many = AddForm(engine: engine, settings: settings, offer: Offer(links: ["https://a.test/[01-12].zip"]))
        try await until("the pattern") { many.links.count == 12 }

        let known = try #require(model.list.items.last { $0.kind == .http }?.base)
        let again = AddForm(engine: engine, settings: settings, offer: Offer(links: [known.url]))
        async let answer = again.submit()
        try await until("the question") { again.adder.question != nil }
        again.adder.answer(again: false)
        #expect(await answer.added.isEmpty)
        #expect(again.adder.skipped == known.id)

        let page = PageForm(engine: engine, settings: settings, address: "example.org/course")
        page.look()
        try await until("the page") { page.progress == .ready }
        #expect(page.folder == "Course material")

        let old = try #require(model.list.items.first { $0.base.needsNewLink })
        #expect(old.base.advice(.computer).steps.first == .newLink)
        model.awaitLink(old.id, true)
        try await until("the row to say it") { old.base.request != nil }
        try await model.renew(old.id, with: "https://a.test/new")
        try await until("the download") { old.state == .downloading }
        try await model.rename(old.id, to: "invoices.zip")
        try await until("the name") { old.filename == "invoices.zip" }

        model.isSlowNow = true
        try await until("slow mode") { model.banners.contains { $0.id == "slow" } }
        model[whenDone: .shutDown] = true
        try await until("the countdown") { model.banners.first?.id == "countdown" }
        model.whenDone = .nothing
        try await until("the end of it") { model.banners.first?.id == "slow" }

        let logins = Logins(engine: engine)
        await logins.load()
        #expect(logins.all?.count == 2)
        var fields = LoginFields(host: "https://a.test/x", username: "ada")
        fields.password = "secret"
        #expect(await logins.save(fields))
        #expect(logins.all?.contains(Login(host: "a.test", username: "ada")) == true)
        #expect(model.notice == nil)
    }

    @Test func programsForVideosCanBeFetched() async throws {
        let fixture = try Fixture()
        let process = try await start("empty", in: fixture)
        defer { kill(process.processIdentifier, SIGKILL) }
        let (engine, model) = fixture.start()
        try await until("the engine answers") { model.connection == .connected }
        let draft = VideoDraft(link: "https://youtu.be/x", engine: engine, settings: MediaSettings())
        await draft.look()
        #expect(draft.progress == .needsPrograms)
        #expect(
            draft.programs.tools?.request
                == "Videos need yt-dlp, FFmpeg and QuickJS. All are free and come from their projects on GitHub (72\u{a0}MB)."
        )
        await draft.getPrograms()
        #expect(draft.progress == .ready)
        #expect(draft.programs.tools?.canBeRemoved == true)
    }

    @Test(arguments: ["everyday", "extreme", "many", "failed", "empty"])
    func allOfThemCanBeShown(_ scene: String) async throws {
        let fixture = try Fixture()
        let process = try await start(scene, in: fixture)
        defer { kill(process.processIdentifier, SIGKILL) }
        let (engine, model) = fixture.start()
        try await until("the engine answers") { model.connection == .connected }
        #expect(model.list.isEmpty == (scene == "empty"))
        for item in model.list.items.prefix(60) {
            let download = item.download
            let details = DetailsModel(downloads: model)
            let raw = try await engine.details(of: item.id)
            details.show(raw, of: download, limitOfAll: 0)
            #expect(!download.statusLine.isEmpty)
            #expect(Fact.about(download, details).contains { $0.title == "Added" })
            #expect(!download.advice(.computer).steps.isEmpty)
            if let graph = details.speed { #expect(graph.scale.top >= graph.received.map(\.speed).max() ?? 0) }
            if let map = details.map { #expect(map.marks.allSatisfy(map.cells.indices.contains)) }
            let selected = raw.torrent?.files.filter(\.selected) ?? []
            #expect(details.files?.chosenSize ?? 0 == selected.reduce(0) { $0 + $1.size })
        }
        let statistics = try await engine.statistics()
        #expect(DayGraph(hours: statistics.hours).days.count == DayGraph.length)
        if scene == "everyday" {
            #expect(model.list.items.contains { $0.kind == .torrent })
            #expect(statistics.speedHistory.contains { $0 > 0 })
        }
    }
}
