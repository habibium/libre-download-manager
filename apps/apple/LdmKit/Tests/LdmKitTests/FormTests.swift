import Foundation
import Testing

@testable import LdmKit

@MainActor
struct AddFormTests {
    let engine = FakeEngine()

    private func form(_ links: String...) -> AddForm {
        AddForm(engine: engine, settings: engine.settings, links: links)
    }

    @Test func aSingleLinkTakesEverything() async {
        let form = form("https://a.test/1")
        form.filename = " name.iso "
        form.directory = "/elsewhere"
        form.connections = 4
        form.limit.isOn = true
        form.limit.text = "2 MB/s"
        form.startsPaused = true
        let result = await form.submit()
        #expect(result == (true, 1))
        let expected = AddRequest(
            url: "https://a.test/1", directory: "/elsewhere", filename: "name.iso", connections: 4,
            speedLimit: 2_000_000, startPaused: true)
        #expect(engine.requests == [expected])
    }

    @Test func defaultsAreLeftToTheEngine() async {
        _ = await form("https://a.test/1").submit()
        #expect(engine.requests == [AddRequest(url: "https://a.test/1")])
    }

    @Test func oneNameDoesNotFitSeveralFiles() async {
        let form = form("https://a.test/1")
        form.filename = "name.iso"
        form.add(["https://a.test/1", "https://a.test/2"])
        #expect(form.links.count == 2)
        #expect(!form.takesFilename)
        _ = await form.submit()
        #expect(engine.requests.map(\.filename) == [nil, nil])
    }

    @Test func whatFailedStays() async {
        engine.refusals = ["add ftp://a.test/2": "Unsupported address"]
        let form = form("https://a.test/1", "ftp://a.test/2", "https://a.test/3")
        let result = await form.submit()
        #expect(result == (false, 2))
        #expect(form.text == "ftp://a.test/2")
        #expect(form.error == "1 of 3 links could not be added:\nftp://a.test/2: Unsupported address")
        _ = await form.submit()
        #expect(form.error == "Unsupported address")
        form.text = "x"
        #expect(form.error == nil)
    }

    @Test func manyFailuresAreNotListedEndlessly() {
        let failures = (1...5).map { (link: "ftp://a.test/\($0)", reason: "Unsupported address") }
        let text = AddForm.describe(failures, of: 9)
        #expect(text.split(separator: "\n").count == 5)
        #expect(text.hasSuffix("… and 2 more"))
    }

    @Test func aStrangeSpeedIsNotIgnored() async {
        let form = form("https://a.test/1")
        form.limit.isOn = true
        form.limit.text = "fast"
        #expect(await form.submit() == (false, nil))
        #expect(form.error == SpeedLimitField.complaint)
        #expect(engine.requests.isEmpty)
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

@MainActor
struct SettingsEditorTests {
    let engine = FakeEngine()
    let editor: SettingsEditor

    init() {
        editor = SettingsEditor(engine: engine, settings: engine.settings)
    }

    @Test func aSeriesOfClicksIsOneUpdate() async {
        for number in 9...12 { editor.setConnections(number) }
        editor.setMaxRetries(5)
        #expect(editor.values.connections == 12)
        #expect(await eventually { !engine.changes.isEmpty })
        #expect(engine.changes == [SettingsChange(connections: 12, maxRetries: 5)])
    }

    @Test func olderValuesDoNotJumpBack() async {
        editor.setConnections(12)
        editor.follow(EngineSettings(downloadDirectory: "/downloads", connections: 3))
        #expect(editor.values.connections == 12)
        await editor.flush()
        #expect(editor.values.connections == 12)
        editor.follow(EngineSettings(downloadDirectory: "/downloads", connections: 3))
        #expect(editor.values.connections == 3)
    }

    @Test func aRefusedChangeIsTakenBack() async {
        engine.refusals = ["settings": "The folder does not exist"]
        editor.setDownloadDirectory("/nowhere")
        await editor.flush()
        #expect(editor.error == "The folder does not exist")
        #expect(editor.values.downloadDirectory == "/downloads")
    }

    @Test func theLimitIsAppliedOnlyIfItChanged() async {
        editor.applyLimit()
        editor.limit.isOn = true
        editor.limit.text = "2"
        editor.applyLimit()
        #expect(editor.limit.text == "2.0 MB/s")
        await editor.flush()
        #expect(engine.changes == [SettingsChange(speedLimit: 2_000_000)])
        editor.limit.isOn = false
        editor.applyLimit()
        await editor.flush()
        #expect(engine.settings.speedLimit == 0)
        editor.follow(EngineSettings(downloadDirectory: "/downloads", speedLimit: 500_000))
        #expect(editor.limit == SpeedLimitField(500_000))
    }
}
