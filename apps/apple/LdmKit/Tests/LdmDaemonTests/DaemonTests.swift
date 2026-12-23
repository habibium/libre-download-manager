import Foundation
import LdmKit
import Testing

@testable import LdmDaemon

#if canImport(Glibc)
    import Glibc
#endif

@Suite(.enabled(if: programs != nil), .timeLimit(.minutes(1)))
@MainActor
struct DaemonTests {
    let fixture: Fixture

    init() throws {
        fixture = try Fixture()
    }

    @Test func aDownloadFromStartToFinish() async throws {
        try fixture.startServer()
        let (engine, model) = try await fixture.startConnected()
        let id = try await engine.add(AddRequest(url: fixture.address + "/slow.bin", filename: "a b.bin"))
        try await until("progress") { model.list[id]!.download.downloaded > 0 }
        #expect(model.list[id]?.state == .downloading)
        #expect(model.list.canPauseAny)

        model.perform(.pause, on: [id])
        try await until("the pause") { model.list[id]?.state == .paused }
        #expect(model.list[id]?.download.text.summary.hasPrefix("Paused · ") == true)
        model.setSpeedLimit(700_000, for: [id])
        try await until("the limit") { model.list[id]?.download.speedLimit == 700_000 }
        model.resumeAll()
        try await until("the transfer") { model.list[id]?.state == .downloading }
        model.setSpeedLimit(0, for: [id])
        try await engine.cancel(id)
        try await until("the cancellation") { model.list[id]?.state == .cancelled }

        let small = try await engine.add(AddRequest(url: fixture.address + "/small.bin"))
        try await until("completion") { model.list[small]?.state == .completed }
        let file = try #require(model.list[small]?.download.file)
        #expect(file.path == fixture.downloads.path + "/small.bin")
        #expect(try Data(contentsOf: file).count == 20_000)
        #expect(model.list.items.map(\.id) == [small, id])

        model.clearFinished()
        model.commitRemoval()
        try await until("an empty list") { model.list.isEmpty }
        #expect(FileManager.default.fileExists(atPath: file.path))
        #expect(model.notice == nil)
    }

    @Test func detailsShowMapSourcesAndSpeed() async throws {
        try fixture.startServer()
        let (engine, downloads) = try await fixture.startConnected()
        let id = try await engine.add(
            AddRequest(
                url: fixture.address + "/mirrored.bin", priority: .high,
                mirrors: [fixture.address + "/mirror-a.bin", fixture.address + "/mirror-slow.bin"]))
        let details = DetailsModel(downloads: downloads)
        let following = Task { await details.follow(id) }
        defer { following.cancel() }
        try await until("the map") { !(details.map?.connections.isEmpty ?? true) }
        #expect(details.map?.cells.count == 256)
        #expect(downloads.list[id]?.priority == .high)
        try await until("two samples") { (details.speed?.received.count ?? 0) >= 2 }
        #expect(details.speed?.isLive == true)
        #expect(details.sources.first?.description.hasPrefix("Original server") == true)
        #expect(details.files == nil && details.peers.isEmpty)

        downloads.lowerPriority(of: [id])
        try await until("the priority") { downloads.list[id]?.priority == .normal }
        try await engine.pause(id)
        try await until("the end of the graph") { details.speed?.isLive == false }
        downloads.showsStatistics = true
        let watching = Task { await downloads.watch() }
        defer { watching.cancel() }
        try await until("the statistics") { downloads.statistics.hours.contains { $0.downloaded > 0 } }
        #expect(downloads.statistics.speedHistory.contains { $0 > 0 })
        #expect(downloads.statistics.freeSpace ?? 0 > 0)
        #expect(downloads.shortage == nil)
    }

    @Test func aWrongChecksumIsNoticed() async throws {
        try fixture.startServer()
        let (engine, model) = try await fixture.startConnected()
        let id = try await engine.add(
            AddRequest(url: fixture.address + "/small.bin", checksum: "md5:" + String(repeating: "0", count: 32)))
        try await until("the failure") { model.list[id]?.state == .failed }
        let advice = try #require(model.list[id]?.download.advice(canChooseFolder: true))
        #expect(advice.steps.first == .startOver, "\(model.list[id]?.download.error ?? "")")
    }

    /// Whether or not this engine knows torrents, there is an answer that can be shown.
    @Test func whatIsNoTorrentIsRefusedInWords() async throws {
        let (engine, _) = try await fixture.startConnected()
        for torrent in [TorrentSource.file("ZGU="), .magnet("magnet:?xt=urn:btih:zz")] {
            do {
                _ = try await engine.inspect(torrent)
                Issue.record("this is no torrent")
            } catch {
                #expect(!error.message.contains("unknown method"), "\(error.message)")
                #expect(error.message.first?.isUppercase == true)
            }
        }
        await #expect(throws: EngineError.self) { try await engine.selectFiles(1, [0]) }
    }

    @Test func failuresAreExplained() async throws {
        try fixture.startServer()
        let (engine, model) = try await fixture.startConnected()
        let id = try await engine.add(AddRequest(url: fixture.address + "/error-404.bin"))
        try await until("the failure") { model.list[id]?.state == .failed }
        #expect(model.list[id]?.download.text.summary.contains("404") == true)
        await #expect(throws: EngineError.self) { try await engine.add(AddRequest(url: "ftp://a.test/x")) }
        do {
            try await engine.pause(999)
        } catch {
            #expect(error.message.first?.isUppercase == true)
        }
    }

    @Test func settingsReachEveryone() async throws {
        let (_, model) = try await fixture.startConnected()
        let editor = SettingsEditor(engine: model.engine, settings: try #require(model.settings))
        editor.connections = 5
        editor.maxConcurrent = 7
        editor.seedRatio = 150
        editor.usesMirrors = false
        #expect(editor.addProxy("proxy.test"))
        await editor.flush()
        try await until("the settings") { model.settings?.connections == 5 }
        #expect(model.settings?.maxConcurrent == 7)
        #expect(model.settings?.seedRatio == 150)
        #expect(model.settings?.usesMirrors == false)
        #expect(model.settings?.githubProxies.last == "https://proxy.test")
        let current: EngineSettings = try fixture.other().call("settings.get", Nothing())
        #expect(current == model.settings)
    }

    @Test func aCrashedEngineIsStartedAgain() async throws {
        try fixture.startServer()
        let (engine, model) = try await fixture.startConnected()
        let id = try await engine.add(AddRequest(url: fixture.address + "/slow.bin"))
        try await until("progress") { model.list[id]!.download.downloaded > 1_000_000 }
        let old = try fixture.pid()
        kill(old, SIGKILL)
        try await until("the loss") { model.connection != .connected }
        guard case .lost(_, let details, _) = model.connection else { return }
        #expect(details == "Reconnecting to the download engine…")
        #expect(!model.list.isEmpty)
        try await until("the return") { model.connection == .connected }
        #expect(try fixture.pid() != old)
        try await until("the transfer") { model.list[id]?.state == .downloading }
        // The old connection for commands is dead, which must not show.
        try await engine.pause(id)
        try await until("the pause") { model.list[id]?.state == .paused }
        #expect(model.list[id]!.download.downloaded > 0)
        #expect(model.notice == nil)
    }

    @Test func aStoppedEngineStaysStopped() async throws {
        let (engine, model) = try await fixture.startConnected()
        let _: Nothing = try fixture.other().call("engine.shutdown", Nothing())
        try await until("the news") { model.connection != .connected }
        guard case .lost(let title, _, let action) = model.connection else { return }
        #expect(title == "Download Engine Stopped")
        #expect(action == "Start Again")
        try await Task.sleep(for: .seconds(2))
        #expect(throws: DaemonError.notRunning) { try fixture.other() }
        do {
            try await engine.pauseAll()
        } catch {
            #expect(error.message == "The download engine is not running")
        }
        engine.retryNow()
        try await until("the return") { model.connection == .connected }
    }

    @Test func anEngineStartedElsewhereIsFound() async throws {
        let (_, model) = try await fixture.startConnected()
        let _: Nothing = try fixture.other().call("engine.shutdown", Nothing())
        try await until("the news") { model.connection != .connected }
        _ = try Launcher(paths: fixture.paths, daemon: programs!.appending(path: "ldmd")).connectOrStart()
        try await until("the return") { model.connection == .connected }
    }

    @Test func stoppingFromTheAppIsFinal() async throws {
        let (engine, model) = try await fixture.startConnected()
        try await engine.shutDown()
        try await until("the news") { model.connection != .connected }
        try await Task.sleep(for: .seconds(1))
        #expect(throws: DaemonError.notRunning) { try fixture.other() }
        // Nothing is left to stop, which is what was wanted.
        try await engine.shutDown()
    }

    @Test func twoAppsShareOneEngine() async throws {
        let models = (0..<5).map { _ in fixture.start().model }
        for model in models {
            try await until("the engine") { model.connection == .connected }
        }
        let pid = try fixture.pid()
        try await Task.sleep(for: .seconds(1))
        #expect(models.allSatisfy { $0.connection == .connected })
        #expect(try fixture.pid() == pid)
    }

    @Test func anOutdatedEngineIsReplacedOnce() async throws {
        let first = try await fixture.startConnected()
        let old = try fixture.pid()
        // The programs of this test all have the same version, so the new one does not fit either.
        let (_, model) = fixture.start(version: "99.0")
        try await until("the new engine") { try fixture.pid() != old && model.connection == .connected }
        let new = try fixture.pid()
        try await Task.sleep(for: .seconds(1))
        #expect(try fixture.pid() == new)
        try await until("the other app") { first.model.connection == .connected }
        #expect(model.settings?.downloadDirectory == fixture.downloads.path)
    }

    @Test func aMissingEngineIsNamed() async throws {
        let (_, model) = fixture.start(daemon: fixture.root.appending(path: "nothing"))
        try await until("the complaint") { model.connection != .starting }
        guard case .lost(_, let details, _) = model.connection else { return }
        #expect(details.hasPrefix("Cannot start the download engine: \(fixture.root.path)/nothing: "), "\(details)")
    }

    @Test func aBrokenEngineIsQuoted() async throws {
        let script = fixture.root.appending(path: "ldmd")
        // Written by another process: a file that this one has open for writing cannot be started,
        // and engines of other tests inherit what is open.
        let command =
            "printf '#!/bin/sh\\necho \"ldmd: the disk is on fire\" >&2\\nexit 1\\n' >\(script.path) && chmod +x \(script.path)"
        let writer = try DetachedProcess(
            URL(filePath: "/bin/sh"), arguments: ["-c", command], environment: [:], log: "/dev/null")
        try await until("the script") { !writer.isRunning }
        let (_, model) = fixture.start(daemon: script)
        try await until("the complaint") { model.connection != .starting }
        guard case .lost(_, let details, _) = model.connection else { return }
        #expect(details == "Cannot start the download engine: the disk is on fire")
    }

    @Test func theEngineEndsWhenTheUserLogsOut() async throws {
        let engine = try DetachedProcess(
            programs!.appending(path: "ldmd"), arguments: ["--detach"],
            environment: ["LDM_STATE_DIR": fixture.paths.stateDirectory], log: "/dev/null")
        try await until("the engine") { try fixture.pid() == engine.id }
        kill(engine.id, SIGTERM)
        try await until("the end") { !engine.isRunning }
    }

    @Test func stateIsPrivate() async throws {
        _ = try await fixture.startConnected()
        func mode(_ path: String) throws -> Int {
            try #require(FileManager.default.attributesOfItem(atPath: path)[.posixPermissions] as? NSNumber).intValue
        }
        #expect(try mode(fixture.paths.stateDirectory) == 0o700)
        #expect(try mode(fixture.paths.log) == 0o600)
        #expect(try mode(fixture.paths.socket) == 0o600)
    }

    @Test func commandsBeforeExitArrive() async throws {
        try fixture.startServer()
        let (engine, model) = try await fixture.startConnected()
        let id = try await engine.add(AddRequest(url: fixture.address + "/slow.bin"))
        try await until("the entry") { model.list[id] != nil }
        let pausing = Task { try await engine.pause(id) }
        try await Task.sleep(for: .milliseconds(20))
        engine.finish()
        let all: [Download] = try fixture.other().call("download.list", Nothing())
        #expect(all.map(\.state) == [.paused])
        _ = try await pausing.value
        // Removed right before the end, too.
        model.perform(.remove, on: [id])
        model.commitRemoval()
        engine.finish()
        let none: [Download] = try fixture.other().call("download.list", Nothing())
        #expect(none.isEmpty)
    }

    @Test func manyDownloadsDoNotOverwhelmTheApp() async throws {
        try fixture.startServer()
        let (engine, model) = try await fixture.startConnected()
        for _ in 1...300 {
            _ = try await engine.add(AddRequest(url: fixture.address + "/slow.bin", startPaused: true))
        }
        try await until("all entries") { model.list.items.count == 300 }
        model.resumeAll()
        // The app does nothing for a while, so events pile up.
        blockMainThread(for: 1)
        model.pauseAll()
        try await until("the pause") { !model.list.canPauseAny }
        #expect(model.list.items.count == 300)
        #expect(model.notice == nil)
    }
}
