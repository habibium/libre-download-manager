import Foundation
import LdmKit
import Testing

@testable import LdmDaemon

/// What came with version 0.2, against the real engine.
@Suite(.enabled(if: programs != nil), .timeLimit(.minutes(1)))
@MainActor
struct EverydayTests {
    let fixture: Fixture

    init() throws {
        fixture = try Fixture()
    }

    private func start() async throws -> (engine: DaemonEngine, model: DownloadsModel) {
        try fixture.startServer()
        return try await fixture.startConnected()
    }

    private func isThere(_ path: String) -> Bool {
        FileManager.default.fileExists(atPath: fixture.downloads.appending(path: path).path)
    }

    @Test func patternsAndWhatIsThereAlready() async throws {
        let (engine, model) = try await start()
        let links = Offer(links: [fixture.address + "/{small,digest}.bin"])
        let form = AddForm(engine: engine, settings: try #require(model.settings), offer: links)
        try await until("the pattern") { form.settledLinks.count == 2 }
        form.startsPaused = true
        #expect(await form.submit().added.count == 2)

        let again = AddForm(engine: engine, settings: try #require(model.settings), offer: links)
        async let result = again.submit()
        try await until("the question") { again.adder.question != nil }
        #expect(again.adder.question?.message == "2 of 2 are in the list already. Download them again?")
        again.adder.answer(again: false)
        #expect(await result.added.isEmpty)
        #expect(again.adder.skipped != nil)
    }

    @Test func aPageOfLinksGoesIntoAFolder() async throws {
        let (engine, model) = try await start()
        let form = PageForm(engine: engine, settings: try #require(model.settings), address: fixture.address + "/")
        form.look()
        try await until("the links") { form.progress == .ready }
        form.folder = "From the Page"
        form.search = "small.bin"
        form.chooseVisible(true)
        #expect(form.chosen.count == 1)
        let id = try #require(await form.submit().added.first)
        try await until("the end") { model.list[id]?.state == .completed }
        #expect(isThere("From the Page/small.bin"))
        #expect(model.list[id]?.base.page == fixture.address + "/")
    }

    @Test func plansHoldAndCanBeBroughtForward() async throws {
        let (engine, model) = try await start()
        var request = AddRequest(url: fixture.address + "/small.bin")
        request.startAt = .now + 86_400
        let id = try await engine.add(request)
        try await until("the plan") { model.list[id]?.base.startAt != nil }
        #expect(model.list[id]?.download.text.summary.hasPrefix("Starts") == true)

        // With something still planned, nothing happens to this computer.
        model.whenDone = .sleep
        try await until("what comes after") { model.status.whenDone == .sleep }
        #expect(model.status.whenDoneAt == nil)
        model.whenDone = .nothing
        try await until("the end of it") { model.status.whenDone == .nothing }

        model.perform(.startNow, on: [id])
        try await until("the end") { model.list[id]?.state == .completed }
    }

    @Test func hoursAndSlowModeExplainThemselves() async throws {
        let (engine, model) = try await start()
        // Two hours that are far from now.
        let minute = TimeWindow.minute(of: .now)
        let editor = SettingsEditor(engine: engine, settings: try #require(model.settings))
        editor.downloadHours = TimeWindow(isOn: true, from: (minute + 600) % 1440, to: (minute + 720) % 1440)
        await editor.flush()
        try await until("the hours") { model.status.waitsUntil != nil }
        let id = try await engine.add(AddRequest(url: fixture.address + "/slow.bin"))
        try await until("the reason") { model.banners.first?.id == "waiting" }
        #expect(model.list[id]?.state == .queued)
        model.startWaiting()
        try await until("the download") { model.list[id]?.state == .downloading }
        model.isSlowNow = true
        try await until("slow mode") { model.banners.map(\.id) == ["slow"] }
        #expect(model.currentLimit == 1_000_000)
    }

    @Test func filesAreRenamedMovedAndSorted() async throws {
        let (engine, model) = try await start()
        _ = try await engine.updateSettings(SettingsChange { $0.sortsIntoFolders = true })
        let id = try await engine.add(AddRequest(url: fixture.address + "/small.bin", filename: "notes.pdf"))
        try await until("the end") { model.list[id]?.state == .completed }
        #expect(model.list[id]?.base.category == "document")
        #expect(isThere("Documents/notes.pdf"))
        #expect(model.list.categories == ["document"])

        try await model.rename(id, to: "letter")
        try await until("the name") { model.list[id]?.filename == "letter.pdf" }
        model.move([id], to: fixture.root.appending(path: "Elsewhere").path)
        try await until("the place") { model.list[id]?.base.directory.hasSuffix("/Elsewhere") == true }
        #expect(FileManager.default.fileExists(atPath: fixture.root.path + "/Elsewhere/letter.pdf"))
        await #expect(throws: EngineError.self) { try await model.rename(id, to: "/") }
        #expect(model.notice == nil)
    }

    @Test func archivesAreUnpacked() async throws {
        let (engine, model) = try await start()
        let id = try await engine.add(AddRequest(url: fixture.address + "/small.bin", filename: "photos.zip"))
        try await until("the end") { model.list[id]?.state == .completed }
        let item = try #require(model.list[id])
        #expect(item.base.canBeUnpacked)
        // What the server has sent is none, and the reason stands in the row.
        model.perform(.unpack, on: [id])
        try await until("the reason") { item.download.text.summary.contains("Not unpacked") }

        let source = fixture.root.appending(path: "source")
        try FileManager.default.createDirectory(at: source, withIntermediateDirectories: true)
        try Data("hello".utf8).write(to: source.appending(path: "readme.txt"))
        let packer = Process()
        packer.executableURL = URL(filePath: "/usr/bin/env")
        packer.arguments = ["tar", "-czf", item.base.file.path, "-C", source.path, "readme.txt"]
        try packer.run()
        packer.waitUntilExit()
        try await model.rename(id, to: "photos.tar.gz")
        try await until("the name") { item.filename == "photos.tar.gz" }
        model.perform(.unpack, on: [id])
        try await until("the folder") { item.base.unpacked != nil }
        #expect(isThere("photos/readme.txt"))
        #expect(!item.base.canBeUnpacked)
    }

    @Test func anotherLinkContinuesADownload() async throws {
        let (engine, model) = try await start()
        let id = try await engine.add(AddRequest(url: fixture.address + "/error-403.bin"))
        try await until("the failure") { model.list[id]?.state == .failed }
        model.awaitLink(id, true)
        try await until("the request") { model.list[id]?.base.request != nil }
        #expect(model.list[id]?.base.advice(.computer).steps.first == .stopWaiting)
        model.awaitLink(id, false)
        try await until("the end of waiting") { model.list[id]?.base.request == nil }
        try await model.renew(id, with: fixture.address + "/small.bin")
        try await until("the end") { model.list[id]?.state == .completed }
        #expect(model.notice == nil)
    }

    @Test func settingsAreCheckedByTheEngine() async throws {
        let (engine, model) = try await start()
        let editor = SettingsEditor(engine: engine, settings: try #require(model.settings))
        #expect(editor.hasUsualCategories && editor.proxy.skipsLocalNetwork)
        #expect(editor.isUsual(.trackers) && editor.isUsual(.proxies))
        editor.save(FileCategory(id: "bad", name: "Bad", folder: "../..", extensions: ["x"]))
        await editor.flush()
        #expect(editor.error != nil)
        #expect(editor.hasUsualCategories, "a refused change is taken back")

        editor.error = nil
        editor.proxy.mode = .manual
        editor.proxy.address = "127.0.0.1:9"
        editor.proxy.username = "ada"
        editor.proxy.password = "p:@/"
        editor.applyProxy()
        await editor.flush()
        #expect(editor.error == nil)
        try await until("the proxy") { model.settings.map { ProxyFields($0.proxy).password } == "p:@/" }

        let logins = Logins(engine: engine)
        var fields = LoginFields(host: "https://Files.Test:8443/x", username: "ada")
        fields.password = "secret"
        #expect(await logins.save(fields))
        #expect(logins.all == [Login(host: "files.test:8443", username: "ada")])
        await logins.remove("files.test:8443")
        #expect(logins.all?.isEmpty == true)
    }
}
