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
