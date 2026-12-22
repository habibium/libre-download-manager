import Foundation

/// A browser that can hand its downloads over.
public struct Browser: Sendable, Equatable, Identifiable {
    enum Family: Sendable {
        case chromium
        case firefox
    }

    public let name: String
    /// Below "Application Support". Exists once the browser has been used.
    let profiles: String
    let manifests: String
    let family: Family

    public var id: String { name }

    private static func chromium(_ name: String, _ profiles: String) -> Browser {
        Browser(name: name, profiles: profiles, manifests: profiles + "/NativeMessagingHosts", family: .chromium)
    }

    public static let all = [
        chromium("Google Chrome", "Google/Chrome"),
        chromium("Chromium", "Chromium"),
        chromium("Microsoft Edge", "Microsoft Edge"),
        chromium("Brave", "BraveSoftware/Brave-Browser"),
        chromium("Vivaldi", "Vivaldi"),
        chromium("Arc", "Arc/User Data"),
        Browser(name: "Firefox", profiles: "Firefox", manifests: "Mozilla/NativeMessagingHosts", family: .firefox),
    ]
}

/// Tells the browsers where to find the program that passes downloads on. An installer would do
/// this once; an app that is only dragged to its place has to look after it itself.
public struct BrowserIntegration: Sendable {
    static let hostName = "io.github.habibium.libre_download_manager"
    /// Follows from "key" in the extension's manifest.json.
    static let chromiumExtension = "ipjajhlephhomffpfadnlfekakjcjiab"
    static let firefoxExtension = "libre-download-manager@habibium.github.io"

    private let support: URL
    private let host: URL

    /// `host` is the `ldm-native-host` to register.
    public init(host: URL, applicationSupport: URL = .homeDirectory.appending(path: "Library/Application Support")) {
        self.host = host
        support = applicationSupport
    }

    /// Those that have been used on this Mac.
    public var installed: [Browser] {
        Browser.all.filter { FileManager.default.fileExists(atPath: support.appending(path: $0.profiles).path) }
    }

    public func isRegistered(with browser: Browser) -> Bool {
        (try? Data(contentsOf: manifest(of: browser))) == content(for: browser)
    }

    /// Adds what is missing and corrects what points elsewhere, for example after the app was
    /// moved. Leaves everything else untouched.
    public func register() throws {
        for browser in installed where !isRegistered(with: browser) {
            let file = manifest(of: browser)
            try FileManager.default.createDirectory(
                at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            try content(for: browser).write(to: file, options: .atomic)
        }
    }

    public func unregister() throws {
        let files = FileManager.default
        for browser in Browser.all {
            let file = manifest(of: browser)
            guard files.fileExists(atPath: file.path) else { continue }
            try files.removeItem(at: file)
            let directory = file.deletingLastPathComponent()
            if try files.contentsOfDirectory(atPath: directory.path).isEmpty { try files.removeItem(at: directory) }
        }
    }

    func manifest(of browser: Browser) -> URL {
        support.appending(path: browser.manifests).appending(path: Self.hostName + ".json")
    }

    private func content(for browser: Browser) -> Data {
        struct Manifest: Encodable {
            var name = BrowserIntegration.hostName
            var description = "Hands downloads to Libre Download Manager"
            var path: String
            var type = "stdio"
            var allowed_origins: [String]?
            var allowed_extensions: [String]?
        }
        var manifest = Manifest(path: host.path)
        switch browser.family {
        case .chromium: manifest.allowed_origins = ["chrome-extension://\(Self.chromiumExtension)/"]
        case .firefox: manifest.allowed_extensions = [Self.firefoxExtension]
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return (try? encoder.encode(manifest)) ?? Data()
    }
}
