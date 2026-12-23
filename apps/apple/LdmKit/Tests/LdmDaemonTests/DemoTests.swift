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
    @Test(arguments: ["everyday", "extreme", "many", "failed", "empty"])
    func allOfThemCanBeShown(_ scene: String) async throws {
        let fixture = try Fixture()
        let process = Process()
        process.executableURL = demo
        process.arguments = [scene]
        process.environment = ["LDM_STATE_DIR": fixture.paths.stateDirectory]
        process.standardOutput = FileHandle.nullDevice
        try process.run()
        defer { kill(process.processIdentifier, SIGKILL) }
        try await until("the socket") { FileManager.default.fileExists(atPath: fixture.paths.socket) }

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
            #expect(!download.advice(canChooseFolder: true).steps.isEmpty)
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
