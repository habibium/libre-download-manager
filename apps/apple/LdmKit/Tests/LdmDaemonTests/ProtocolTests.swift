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
         "error":null,"created_at":1,"finished_at":null,"kind":"torrent","priority":"low","sources":1,
         "uploaded":5,"upload_speed":7,"verified":true,
         "text":{"status":"s","size":"z","speed":"","eta":"","summary":"m"},"from_the_future":[1]}
        """

    @Test func snapshots() throws {
        let settings = #"""
            {"download_dir":"/d","connections":8,"max_concurrent":3,"speed_limit":0,"max_retries":8,"use_mirrors":true,\#
            "github_proxies":["https://p.test"],"upload_limit":0,"seed_ratio":100,"torrent_port":0,"torrent_upnp":false,"extra_trackers":true,\#
            "tracker_lists":[],"proxy":{"mode":"manual","url":"socks5://p.test","bypass":["a.test"]},\#
            "categories":[{"id":"x","name":"X","folder":"x","extensions":["y"]}],"sort_into_folders":true,\#
            "unpack":true,"delete_unpacked":true,"download_hours":{"is_on":true,"days":3,"from":1,"to":2},\#
            "slow_hours":{"is_on":false,"days":127,"from":540,"to":1020},"slow_now":true,"slow_limit":5,\#
            "keep_awake":false,"start_at_login":true,"run_after":["/bin/true","{file}"],\#
            "media":{"format":"mp3","max_height":720,"subtitles":["en"],"update_tools":false}}
            """#
        let notification = try read(
            #"""
            {"jsonrpc":"2.0","method":"snapshot","params":{"downloads":[\#(full)],"settings":\#(settings),\#
            "status":{"waits_until":60,"is_slow":true,"when_done":"shut_down","when_done_at":null}}}
            """#)
        guard case .message(.snapshot(let downloads, let current, let status)) = notification else {
            throw WaitedInVain(what: "")
        }
        #expect(downloads.map(\.id) == [3])
        #expect(downloads[0].downloaded == .max)
        #expect(downloads[0].fraction == nil)
        #expect((downloads[0].kind, downloads[0].priority, downloads[0].isVerified) == (.torrent, .low, true))
        #expect(downloads[0].uploadSpeed == 7)
        #expect(
            status == EngineStatus(waitsUntil: Date(timeIntervalSince1970: 60), isSlow: true, whenDone: .shutDown))
        var expected = EngineSettings(downloadDirectory: "/d", githubProxies: ["https://p.test"])
        (expected.usesMoreTrackers, expected.trackerLists) = (true, [])
        expected.proxy = ProxySettings(mode: .manual, url: "socks5://p.test", bypass: ["a.test"])
        expected.categories = [FileCategory(id: "x", name: "X", folder: "x", extensions: ["y"])]
        (expected.sortsIntoFolders, expected.unpacks, expected.deletesUnpacked) = (true, true, true)
        expected.downloadHours = TimeWindow(isOn: true, days: 3, from: 1, to: 2)
        (expected.slowNow, expected.slowLimit, expected.keepsAwake) = (true, 5, false)
        (expected.startsAtLogin, expected.runAfter) = (true, ["/bin/true", "{file}"])
        expected.media = MediaSettings(format: .mp3, maxHeight: 720, subtitles: ["en"], updatesTools: false)
        #expect(current == expected)
    }

    @Test func events() throws {
        guard
            case .message(.updated(let download)) = try read(
                #"{"method":"event","params":{"type":"updated","data":\#(full)}}"#)
        else { throw WaitedInVain(what: "") }
        #expect((download.state, download.text.summary) == (.downloading, "m"))
        guard case .message(.removed(7)) = try read(#"{"method":"event","params":{"type":"removed","data":7}}"#)
        else { throw WaitedInVain(what: "") }
        guard
            case .message(.status(let status)) = try read(
                #"{"method":"event","params":{"type":"status","data":{"when_done":"sleep","when_done_at":9}}}"#)
        else { throw WaitedInVain(what: "") }
        #expect(status == EngineStatus(whenDone: .sleep, whenDoneAt: Date(timeIntervalSince1970: 9)))
        guard case .shutdown = try read(#"{"jsonrpc":"2.0","method":"shutdown","params":null}"#)
        else { throw WaitedInVain(what: "") }
    }

    @Test func whatANewerEngineSaysIsSkipped() throws {
        guard case .unknown = try read(#"{"method":"party"}"#) else { throw WaitedInVain(what: "") }
        guard case .unknown = try read(#"{"method":"event","params":{"type":"party","data":1}}"#)
        else { throw WaitedInVain(what: "") }
    }
}

struct RequestTests {
    @Test func whatIsMissingIsNotSent() throws {
        var request = AddRequest(url: "https://a.test/1")
        func sent() throws -> [String: Any] {
            try #require(try JSONSerialization.jsonObject(with: JSONEncoder().encode(request)) as? [String: Any])
        }
        #expect(
            try Set(sent().keys) == ["url", "speed_limit", "start_paused", "priority", "mirrors", "if_known"])
        #expect(try sent()["if_known"] as? String == "add")
        request.refusesKnown = true
        request.startAt = Date(timeIntervalSince1970: 1_800_000_000.7)
        request.media = MediaRequest(format: .compatible, maxHeight: 1080, subtitles: ["en"])
        #expect(try sent()["if_known"] as? String == "refuse")
        #expect(try sent()["start_at"] as? Int == 1_800_000_000)
        #expect((try sent()["media"] as? [String: Any])?["max_height"] as? Int == 1080)
    }

    @Test func changesNameOnlyWhatChanged() throws {
        let change = SettingsChange { $0.slowNow = true }
        #expect(try String(decoding: JSONEncoder().encode(change), as: UTF8.self) == #"{"slow_now":true}"#)
    }
}

struct DetailsDecodingTests {
    @Test func everythingAboutATorrent() throws {
        let json = """
            {"id":3,"map":[0,50,100],"speed_history":[1,2],"upload_history":[0,3],
             "connections":[{"source":0,"start":0,"position":5,"end":9,"speed":4}],
             "sources":[{"host":"a.test","role":"proxy","state":"slow","connections":1,"speed":2,"downloaded":3,"note":"x"}],
             "average_speed":5,"peak_speed":6,"active_seconds":7,"checksum":"sha256:ff",
             "torrent":{"info_hash":"ab","files":[{"index":0,"path":"a/b","size":9,"downloaded":4,"selected":true}],
              "peers":[{"address":"1.2.3.4:5","client":"qBittorrent 5.1","speed":1,"upload_speed":2,"progress":0.5}],
              "known_peers":8,"trackers":["udp://t"],"piece_length":16384,"pieces":3,"is_private":false}}
            """
        let details: DownloadDetails = try decode(Data(json.utf8))
        #expect(details.map == [0, 50, 100])
        #expect(details.connections == [Connection(position: 5, speed: 4)])
        #expect(details.sources.first?.state == .slow)
        #expect(details.torrent?.peers.first?.progress == 0.5)
        #expect(details.torrent?.knownPeers == 8)
        let preview: TorrentPreview = try decode(
            Data(#"{"name":"x","info_hash":"ab","total":9,"files":[]}"#.utf8))
        #expect(preview == TorrentPreview(name: "x", files: []))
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
