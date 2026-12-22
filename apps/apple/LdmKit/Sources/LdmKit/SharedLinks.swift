import Foundation

/// Links handed over by the share extension, which cannot start the app or its engine.
public struct SharedLinks: Sendable {
    private static let group = "group.io.github.habibium.LibreDownloadManager"

    private let folder: URL

    init(folder: URL) {
        self.folder = folder
    }

    /// `nil` if the app was signed without the folder that it shares with its extension.
    public init?() {
        #if canImport(Darwin)
            let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: Self.group)
            guard let container else { return nil }
            folder = container.appending(path: "links", directoryHint: .isDirectory)
        #else
            return nil
        #endif
    }

    public func add(_ links: [String]) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // The time keeps the order, and one file per call needs no locking between processes.
        let name = String(format: "%.6f", Date.now.timeIntervalSince1970) + "-" + UUID().uuidString
        try Data(links.joined(separator: "\n").utf8).write(to: folder.appending(path: name), options: .atomic)
    }

    /// Returns all links and forgets them.
    public func take() -> [String] {
        let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        let text = files.sorted { $0.lastPathComponent < $1.lastPathComponent }.map { file in
            defer { try? FileManager.default.removeItem(at: file) }
            return (try? String(contentsOf: file, encoding: .utf8)) ?? ""
        }
        return Links.find(in: text.joined(separator: "\n"))
    }
}
