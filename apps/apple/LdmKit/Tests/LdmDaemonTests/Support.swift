import Foundation
import LdmKit
import Testing

@testable import LdmDaemon

/// Folder with `ldmd` and `ldm-testserver`. Tests with a real engine are skipped without it.
let programs = ProcessInfo.processInfo.environment["LDM_TEST_PROGRAMS"].map { URL(filePath: $0) }

final class TemporaryFolder: Sendable {
    let url: URL

    init() throws {
        // Short, because the path of a socket may only have about 100 bytes.
        url = URL(filePath: "/tmp/ldm-\(UInt32.random(in: 0...UInt32.max))")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    }

    deinit {
        try? FileManager.default.removeItem(at: url)
    }
}

/// An engine that touches nothing outside its own folder, and a server to download from.
@MainActor
final class Fixture {
    private let folder: TemporaryFolder
    private var server: Process?
    private(set) var address = ""
    private var started: [DaemonEngine] = []
    let root: URL
    let paths: EnginePaths

    init() throws {
        folder = try TemporaryFolder()
        root = folder.url
        paths = EnginePaths(environment: ["LDM_STATE_DIR": root.path + "/state"])
    }

    isolated deinit {
        // It inherits blocked signals, so nothing weaker would reach it.
        if let server { kill(server.processIdentifier, SIGKILL) }
        for engine in started { engine.follower.stopsDeliberately = true }
        if let connection = try? CallConnection(path: paths.socket, timeout: 10) {
            let _: Nothing? = try? connection.call("engine.shutdown", Nothing())
        }
    }

    var downloads: URL { root.appending(path: "Downloads") }

    func startServer() throws {
        let process = Process()
        process.executableURL = programs!.appending(path: "ldm-testserver")
        process.arguments = ["--port", "0"]
        let output = Pipe()
        process.standardOutput = output
        try process.run()
        server = process
        var text = ""
        while !text.contains("\n") {
            text += String(decoding: output.fileHandleForReading.availableData, as: UTF8.self)
        }
        address = String(try #require(text.firstMatch(of: /Index: (\S+)\//)).1)
    }

    /// A model that shows what the engine reports, with a download folder in this fixture.
    func start(version: String? = nil, daemon: URL? = nil) -> (engine: DaemonEngine, model: DownloadsModel) {
        let engine = DaemonEngine(
            paths: paths, daemon: daemon ?? programs!.appending(path: "ldmd"), version: version)
        let model = DownloadsModel(engine: engine)
        engine.start { model.receive($0) }
        started.append(engine)
        return (engine, model)
    }

    func startConnected() async throws -> (engine: DaemonEngine, model: DownloadsModel) {
        let (engine, model) = start()
        try await until("the engine answers") { model.connection == .connected }
        _ = try await engine.updateSettings(SettingsChange { $0.downloadDirectory = downloads.path })
        return (engine, model)
    }

    /// Another client, such as the `ldm` command.
    func other() throws -> CallConnection {
        try CallConnection(path: paths.socket, timeout: 10)
    }

    func pid() throws -> Int32 {
        let info: EngineInfo = try other().call("engine.info", Nothing())
        return info.pid
    }
}

struct WaitedInVain: Error {
    var what: String
}

@MainActor
func until(_ what: String, _ condition: () throws -> Bool) async throws {
    for _ in 0..<2000 {
        if (try? condition()) == true { return }
        try await Task.sleep(for: .milliseconds(10))
    }
    throw WaitedInVain(what: what)
}

@MainActor
func blockMainThread(for seconds: TimeInterval) {
    Thread.sleep(forTimeInterval: seconds)
}
