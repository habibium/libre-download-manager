import Foundation
import Testing

@testable import LdmDaemon

private var files: FileManager { .default }

struct BrowserIntegrationTests {
    let folder: TemporaryFolder
    let support: URL

    init() throws {
        folder = try TemporaryFolder()
        support = folder.url.appending(path: "Application Support")
        for profiles in ["Google/Chrome", "Arc/User Data", "Firefox"] {
            try files.createDirectory(at: support.appending(path: profiles), withIntermediateDirectories: true)
        }
    }

    private func integration(_ app: String) -> BrowserIntegration {
        BrowserIntegration(host: URL(filePath: "\(app)/Contents/MacOS/ldm-native-host"), applicationSupport: support)
    }

    private func manifest(_ folder: String) throws -> [String: Any] {
        let file = support.appending(
            path: "\(folder)/NativeMessagingHosts/io.github.habibium.libre_download_manager.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any])
    }

    @Test func onlyUsedBrowsersAreTouched() throws {
        let integration = integration("/Applications/X.app")
        #expect(integration.installed.map(\.name) == ["Google Chrome", "Arc", "Firefox"])
        try integration.register()
        let chrome = try manifest("Google/Chrome")
        #expect(chrome["path"] as? String == "/Applications/X.app/Contents/MacOS/ldm-native-host")
        #expect(chrome["type"] as? String == "stdio")
        #expect(chrome["allowed_origins"] as? [String] == ["chrome-extension://ipjajhlephhomffpfadnlfekakjcjiab/"])
        #expect(chrome["allowed_extensions"] == nil)
        #expect(
            try manifest("Mozilla")["allowed_extensions"] as? [String] == ["libre-download-manager@habibium.github.io"])
        #expect(try manifest("Arc/User Data").count == 5)
        #expect(!files.fileExists(atPath: support.appending(path: "Chromium").path))
    }

    @Test func aMovedAppIsFoundAgain() throws {
        try integration("/Users/ada/Downloads/X.app").register()
        let integration = integration("/Applications/X.app")
        #expect(integration.installed.allSatisfy { !integration.isRegistered(with: $0) })
        try integration.register()
        #expect(integration.installed.allSatisfy { integration.isRegistered(with: $0) })
        #expect(
            try manifest("Google/Chrome")["path"] as? String == "/Applications/X.app/Contents/MacOS/ldm-native-host")
    }

    @Test func removalLeavesOtherProgramsAlone() throws {
        let integration = integration("/Applications/X.app")
        try integration.register()
        let other = support.appending(path: "Google/Chrome/NativeMessagingHosts/com.other.json")
        try Data("{}".utf8).write(to: other)
        try integration.unregister()
        #expect(try files.contentsOfDirectory(atPath: other.deletingLastPathComponent().path) == ["com.other.json"])
        #expect(!files.fileExists(atPath: support.appending(path: "Mozilla/NativeMessagingHosts").path))
        try integration.unregister()
    }
}

struct CommandLineToolTests {
    let folder: TemporaryFolder
    let shared: URL
    let own: URL

    init() throws {
        folder = try TemporaryFolder()
        shared = folder.url.appending(path: "shared")
        own = folder.url.appending(path: "own")
        for directory in [shared, own] { try files.createDirectory(at: directory, withIntermediateDirectories: true) }
    }

    private func tool(_ app: String = "/Applications/X.app") -> CommandLineTool {
        CommandLineTool(tool: URL(filePath: "\(app)/Contents/MacOS/ldm"), directories: [shared, own])
    }

    private func target(_ directory: URL) -> String? {
        try? files.destinationOfSymbolicLink(atPath: directory.appending(path: "ldm").path)
    }

    @Test func installsAndRemovesItsLink() throws {
        #expect(tool().status == .missing)
        try tool().install()
        #expect(tool().status == .installed(shared.appending(path: "ldm")))
        #expect(target(shared) == "/Applications/X.app/Contents/MacOS/ldm")
        #expect(target(own) == nil)
        try tool().remove()
        #expect(tool().status == .missing)
    }

    @Test func fallsBackToTheUsersOwnFolder() throws {
        try files.setAttributes([.posixPermissions: 0o555], ofItemAtPath: shared.path)
        defer { try? files.setAttributes([.posixPermissions: 0o755], ofItemAtPath: shared.path) }
        try tool().install()
        #expect(tool().status == .installed(own.appending(path: "ldm")))
    }

    @Test func followsTheApp() throws {
        try tool("/Users/ada/Downloads/X.app").install()
        try tool().repair()
        #expect(target(shared) == "/Applications/X.app/Contents/MacOS/ldm")
    }

    @Test func leavesOtherProgramsAlone() throws {
        let other = shared.appending(path: "ldm")
        try Data().write(to: other)
        #expect(tool().status == .taken(other))
        try tool().install()
        try tool().repair()
        try tool().remove()
        #expect(files.fileExists(atPath: other.path))
        #expect(target(own) == nil)
    }
}

struct AppLocationTests {
    @Test func aRandomFolderIsNotPermanent() {
        #expect(!AppLocation.isPermanent(URL(filePath: "/private/var/folders/x/T/AppTranslocation/1-2/d/X.app")))
        #expect(AppLocation.isPermanent(URL(filePath: "/tmp")))
    }
}
