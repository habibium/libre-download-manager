import Foundation
import LdmKit

/// Tells which downloads have ended since they were last seen running.
public struct EndedDownloads: Sendable {
    private var running: Set<DownloadID> = []

    public init() {}

    /// Returns the downloads that `message` ends, completed or failed.
    public mutating func update(with message: EngineMessage) -> [Download] {
        switch message {
        case .snapshot(let downloads, _):
            let ended = downloads.filter { running.contains($0.id) && hasEnded($0) }
            running = Set(downloads.filter(\.state.canPause).map(\.id))
            return ended
        case .added(let download), .updated(let download):
            if download.state.canPause {
                running.insert(download.id)
            } else if running.remove(download.id) != nil, hasEnded(download) {
                return [download]
            }
            return []
        case .removed(let id):
            running.remove(id)
            return []
        case .settings, .lost, .stopped:
            return []
        }
    }

    private func hasEnded(_ download: Download) -> Bool {
        download.state == .completed || download.state == .failed
    }
}

/// Remembers which downloads failed while there was no network, to continue them once it is back.
public struct OfflineFailures: Sendable {
    private var isOnline = true
    private var failed: Set<DownloadID> = []

    public init() {}

    public mutating func add(_ ended: [Download]) {
        if !isOnline { failed.formUnion(ended.filter { $0.state == .failed }.map(\.id)) }
    }

    /// Returns what to continue now.
    public mutating func networkChanged(isOnline: Bool) -> Set<DownloadID> {
        self.isOnline = isOnline
        guard isOnline else { return [] }
        defer { failed = [] }
        return failed
    }
}

extension Download {
    /// Whether the system goes on with this download while the app is suspended. Not known before
    /// the server has answered.
    public var continuesInBackground: Bool? {
        guard state.isActive else { return nil }
        if resumable == false { return false }
        // Credentials stay in the app, as the system may send them to the target of a redirect.
        if let components = URLComponents(string: url), components.user != nil || components.password != nil {
            return false
        }
        return resumable
    }
}

/// Links handed over by the share extension, which cannot start the app or its engine.
public struct SharedLinks: Sendable {
    private let folder: URL

    public init(folder: URL) {
        self.folder = folder
    }

    /// The folder that the app shares with its extension, or `nil` if the app was signed without it.
    public init?(group: String) {
        #if canImport(Darwin)
            let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)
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
