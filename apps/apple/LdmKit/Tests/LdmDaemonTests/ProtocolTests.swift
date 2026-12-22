import Foundation
import LdmKit
import Testing

@testable import LdmDaemon

struct PathTests {
    @Test func theDefaultsAreThoseOfTheEngine() {
        let paths = EnginePaths(environment: ["HOME": "/Users/ada"])
        #expect(paths.stateDirectory == "/Users/ada/Library/Application Support/libre-download-manager")
        #expect(paths.socket == paths.stateDirectory + "/engine.sock")
        #expect(!paths.isIsolated)
    }

    @Test func bothCanBeOverridden() {
        let state = EnginePaths(environment: ["HOME": "/Users/ada", "LDM_STATE_DIR": "/tmp/x"])
        #expect((state.stateDirectory, state.socket, state.isIsolated) == ("/tmp/x", "/tmp/x/engine.sock", true))
        let socket = EnginePaths(environment: [
            "HOME": "/Users/ada", "LDM_SOCKET": "/tmp/s", "LDM_STATE_DIR": "relative",
        ])
        #expect((socket.socket, socket.isIsolated) == ("/tmp/s", false))
        #expect(socket.stateDirectory.hasPrefix("/Users/ada/"))
    }

    @Test func theEngineIsNextToTheApp() {
        let app = URL(filePath: "/Applications/X.app/Contents/MacOS/X")
        #expect(EnginePaths.daemon(environment: [:], executable: app).path == "/Applications/X.app/Contents/MacOS/ldmd")
        #expect(EnginePaths.daemon(environment: ["LDM_DAEMON": "/opt/ldmd"], executable: app).path == "/opt/ldmd")
    }

    @Test func aPathThatIsTooLongIsReported() {
        let path = "/tmp/" + String(repeating: "x", count: 200)
        #expect(throws: DaemonError.system(ENAMETOOLONG)) { try LineSocket(path: path, timeout: nil) }
        let paths = EnginePaths(environment: ["LDM_STATE_DIR": path])
        #expect(throws: DaemonError.system(ENAMETOOLONG)) {
            try Launcher(paths: paths, daemon: URL(filePath: "/bin/false")).connectOrStart()
        }
    }
}

struct NotificationTests {
    private func read(_ json: String) throws -> EngineNotification {
        try decode(Data(json.utf8))
    }

    private let full = """
        {"id":3,"url":"https://e.com/a","filename":"a","directory":"/d","state":"downloading","total":null,
         "downloaded":18446744073709551615,"speed":1,"eta_seconds":null,"connections":2,"resumable":true,"speed_limit":0,
         "error":null,"created_at":1,"finished_at":null,
         "text":{"status":"s","size":"z","speed":"","eta":"","summary":"m"},"from_the_future":[1]}
        """

    @Test func snapshots() throws {
        let settings = #"{"download_dir":"/d","connections":8,"max_concurrent":3,"speed_limit":0,"max_retries":8}"#
        let notification = try read(
            #"{"jsonrpc":"2.0","method":"snapshot","params":{"downloads":[\#(full)],"settings":\#(settings)}}"#)
        guard case .message(.snapshot(let downloads, let current)) = notification else { throw WaitedInVain(what: "") }
        #expect(downloads.map(\.id) == [3])
        #expect(downloads[0].downloaded == .max)
        #expect(downloads[0].fraction == nil)
        #expect(current == EngineSettings(downloadDirectory: "/d"))
    }

    @Test func events() throws {
        guard
            case .message(.updated(let download)) = try read(
                #"{"method":"event","params":{"type":"updated","data":\#(full)}}"#)
        else { throw WaitedInVain(what: "") }
        #expect((download.state, download.text.summary) == (.downloading, "m"))
        guard case .message(.removed(7)) = try read(#"{"method":"event","params":{"type":"removed","data":7}}"#)
        else { throw WaitedInVain(what: "") }
        guard case .shutdown = try read(#"{"jsonrpc":"2.0","method":"shutdown","params":null}"#)
        else { throw WaitedInVain(what: "") }
    }

    @Test func whatANewerEngineSaysIsSkipped() throws {
        guard case .unknown = try read(#"{"method":"party"}"#) else { throw WaitedInVain(what: "") }
        guard case .unknown = try read(#"{"method":"event","params":{"type":"party","data":1}}"#)
        else { throw WaitedInVain(what: "") }
    }
}

struct AnnouncementTests {
    @Test func comesThroughTheEnvironment() {
        let message = #"{"id":3,"title":"Download finished","body":"a \"b\".zip"}"#
        #expect(Announcement(environment: ["LDM_NOTIFICATION": message])?.body == #"a "b".zip"#)
        #expect(Announcement(environment: ["LDM_NOTIFICATION": "x"]) == nil)
        #expect(Announcement(environment: [:]) == nil)
    }
}
