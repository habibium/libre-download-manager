import Foundation
import Testing

@testable import LdmKit

@MainActor
struct AddFormTests {
    let engine = FakeEngine()

    private let magnet = "magnet:?xt=urn:btih:abcdef&dn=Some+Film"

    private func form(_ links: String...) -> AddForm {
        AddForm(engine: engine, settings: engine.settings, offer: Offer(links: links))
    }

    /// Without what is the same for all.
    private func sent() -> [AddRequest] {
        engine.requests.map { request in
            var request = request
            request.refusesKnown = false
            return request
        }
    }

    private func torrent(_ content: String) throws -> TorrentData {
        try JSONDecoder().decode(TorrentData.self, from: Data(#"{"name":"\#(content)","base64":"\#(content)"}"#.utf8))
    }

    @Test func aSingleLinkTakesEverything() async {
        let form = form("https://a.test/1")
        form.filename = " name.iso "
        form.directory = "/elsewhere"
        form.connections = 4
        form.limit.isOn = true
        form.limit.text = "2 MB/s"
        form.startsPaused = true
        form.priority = .high
        form.checksum = String(repeating: "A", count: 32)
        form.mirrors = "https://b.test/1 \n http://c.test/1"
        #expect(form.checksumHint! == ("MD5", true))
        let result = await form.submit()
        #expect(result == (true, [1]))
        let expected = AddRequest(
            url: "https://a.test/1", directory: "/elsewhere", filename: "name.iso", connections: 4,
            speedLimit: 2_000_000, startPaused: true, priority: .high,
            checksum: "md5:" + String(repeating: "a", count: 32), mirrors: ["https://b.test/1", "http://c.test/1"])
        #expect(sent() == [expected])
    }

    @Test func defaultsAreLeftToTheEngine() async {
        _ = await form("https://a.test/1").submit()
        #expect(sent() == [AddRequest(url: "https://a.test/1")])
    }

    @Test func oneNameDoesNotFitSeveralFiles() async {
        let form = form("https://a.test/1")
        form.filename = "name.iso"
        form.checksum = "wrong"
        form.add(Offer(links: ["https://a.test/1", "https://a.test/2"]))
        #expect(form.links.count == 2)
        #expect(!form.isSingleFile)
        #expect(await form.submit().isDone)
        #expect(engine.requests.map(\.filename) == [nil, nil])
    }

    @Test func wrongOptionsAreNotIgnored() async {
        let form = form("https://a.test/1")
        form.checksum = "abcdef0123"
        #expect(await !form.submit().isDone)
        #expect(form.error == "The checksum is not complete: 10 of the 32 characters of MD5")
        #expect(form.hasWrongOption)
        form.checksum = ""
        form.mirrors = "ftp://b.test/1"
        _ = await form.submit()
        #expect(form.error?.contains("ftp://b.test/1") == true)
        form.mirrors = ""
        form.limit.isOn = true
        form.limit.text = "fast"
        _ = await form.submit()
        #expect(form.error == SpeedLimitField.complaint)
        #expect(engine.requests.isEmpty)
    }

    @Test func aMagnetLinkShowsItsFiles() async throws {
        let form = form(magnet)
        #expect(await eventually { !form.torrents.isEmpty })
        let torrent = form.torrents[0]
        #expect(["Some Film", "Film"].contains(torrent.name))
        #expect(!form.isSingleFile)
        #expect(await eventually { torrent.progress == .ready })
        #expect(torrent.name == "Film")
        torrent.files.toggle(torrent.files.rows[0].id)
        torrent.files.toggle(torrent.files.rows[0].id)
        #expect(torrent.hasNothingChosen && !form.canSubmit)
        torrent.files.toggle(try #require(torrent.files.rows.last).id)
        #expect(await form.submit().isDone)
        #expect(sent() == [AddRequest(url: magnet, files: [0])])
    }

    @Test func magnetLinksGoWithTheirLine() async {
        let form = form(magnet, "https://a.test/1")
        #expect(await eventually { form.torrents.count == 1 })
        form.text = "https://a.test/1"
        #expect(form.torrents.isEmpty)
        #expect(form.isSingleFile)
        form.text = magnet
        #expect(await eventually { form.torrents.count == 1 })
        form.remove(form.torrents[0])
        #expect(form.text.isEmpty && !form.canSubmit)
    }

    @Test func torrentFilesNeedNoLink() async throws {
        let form = form()
        #expect(!form.canSubmit)
        form.add(Offer(torrents: [try torrent("ZGU="), try torrent("ZGU=")]))
        #expect(form.torrents.count == 1)
        #expect(await eventually { form.torrents[0].progress == .ready })
        form.torrents[0].files.choose(form.torrents[0].files.rows[0].id, true)
        #expect(await form.submit().isDone)
        #expect(sent() == [AddRequest(url: "", torrent: "ZGU=")])
    }

    @Test func anEngineWithoutTorrentsIsNotTheEnd() async throws {
        engine.refusals = ["inspect": "The download engine cannot do that yet", "add ": "No torrents yet"]
        let form = form("https://a.test/1")
        form.add(Offer(torrents: [try torrent("ZGU=")]))
        #expect(await eventually { form.torrents[0].summary == "The download engine cannot do that yet" })
        #expect(form.canSubmit)
        let result = await form.submit()
        #expect(result == (false, [1]))
        #expect(form.text.isEmpty)
        #expect(form.torrents.count == 1)
        #expect(form.error == "1 of 2 downloads could not be added:\nZGU=: No torrents yet")
    }

    @Test func whatFailedStays() async {
        engine.refusals = ["add ftp://a.test/2": "Unsupported address"]
        let form = form("https://a.test/1", "ftp://a.test/2", "https://a.test/3")
        let result = await form.submit()
        #expect(result == (false, [1, 2]))
        #expect(form.text == "ftp://a.test/2")
        #expect(form.error == "1 of 3 downloads could not be added:\nftp://a.test/2: Unsupported address")
        _ = await form.submit()
        #expect(form.error == "Unsupported address")
        form.text = "x"
        #expect(form.error == nil)
    }

    @Test func manyFailuresAreNotListedEndlessly() {
        let failures = (1...5).map { (name: "ftp://a.test/\($0)", reason: "Unsupported address") }
        let text = Adder.describe(failures, of: 9)
        #expect(text.split(separator: "\n").count == 5)
        #expect(text.hasSuffix("… and 2 more"))
    }

    @Test func closingTheDialogStopsTheRest() async {
        engine.delay = .milliseconds(50)
        let form = form("https://a.test/1", "https://a.test/2")
        async let result = form.submit()
        #expect(await eventually { form.isBusy })
        #expect(!form.canSubmit)
        form.abandon()
        _ = await result
        #expect(engine.requests.count == 1)
    }
}

struct SharedOffersTests {
    @Test func offersArriveOnceAndInOrder() throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: folder) }
        let shared = SharedOffers(folder: folder)
        #expect(shared.take().isEmpty)
        try shared.add(Offer(links: ["https://a.test/2", "https://a.test/1"]))
        try shared.add(Offer(links: ["https://a.test/3", "https://a.test/1"]))
        #expect(shared.take().links == ["https://a.test/2", "https://a.test/1", "https://a.test/3"])
        #expect(shared.take().isEmpty)
    }
}

@MainActor
struct SettingsEditorTests {
    let engine = FakeEngine()
    let editor: SettingsEditor

    init() {
        editor = SettingsEditor(engine: engine, settings: engine.settings)
    }

    @Test func aSeriesOfClicksIsOneUpdate() async {
        for number in 9...12 { editor.connections = number }
        editor.maxRetries = 5
        #expect(editor.values.connections == 12)
        #expect(await eventually { !engine.changes.isEmpty })
        #expect(
            engine.changes == [
                SettingsChange {
                    $0.connections = 12
                    $0.maxRetries = 5
                }
            ])
    }

    @Test func olderValuesDoNotJumpBack() async {
        editor.connections = 12
        editor.follow(EngineSettings(downloadDirectory: "/downloads", connections: 3))
        #expect(editor.values.connections == 12)
        await editor.flush()
        #expect(editor.values.connections == 12)
        editor.follow(EngineSettings(downloadDirectory: "/downloads", connections: 3))
        #expect(editor.values.connections == 3)
    }

    @Test func aRefusedChangeIsTakenBack() async {
        engine.refusals = ["settings": "The folder does not exist"]
        editor.downloadDirectory = "/nowhere"
        await editor.flush()
        #expect(editor.error == "The folder does not exist")
        #expect(editor.values.downloadDirectory == "/downloads")
    }

    @Test func theLimitIsAppliedOnlyIfItChanged() async {
        editor.applyLimits()
        editor.limit.isOn = true
        editor.limit.text = "2"
        editor.applyLimits()
        #expect(editor.limit.text == "2.0\u{a0}MB/s")
        await editor.flush()
        #expect(engine.changes == [SettingsChange { $0.speedLimit = 2_000_000 }])
        editor.limit.isOn = false
        editor.applyLimits()
        await editor.flush()
        #expect(engine.settings.speedLimit == 0)
        editor.follow(EngineSettings(downloadDirectory: "/downloads", speedLimit: 500_000))
        #expect(editor.limit == SpeedLimitField(500_000))
    }

    @Test func proxiesCanBeArranged() async {
        #expect(editor.isUsual(.proxies))
        #expect(!editor.add("ftp://x", to: .proxies))
        #expect(editor.error != nil)
        #expect(editor.add(" my-proxy.test/ ", to: .proxies))
        #expect(editor[.proxies].last == "https://my-proxy.test")
        #expect(editor.add("https://my-proxy.test", to: .proxies))
        #expect(editor[.proxies].count == 4)
        editor.move(from: [3], to: 0, in: .proxies)
        #expect(editor[.proxies].first == "https://my-proxy.test")
        editor.move(from: [0], to: 2, in: .proxies)
        #expect(editor[.proxies][1] == "https://my-proxy.test")
        editor.remove(at: [0, 1], from: .proxies)
        await editor.flush()
        #expect(engine.settings.githubProxies == Array(EngineSettings.usualProxies.suffix(2)))
        editor.restore(.proxies)
        #expect(editor.isUsual(.proxies))
    }
}
