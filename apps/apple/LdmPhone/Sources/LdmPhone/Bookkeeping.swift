import Foundation
import LdmKit

/// Tells which downloads have ended since they were last seen running.
public struct EndedDownloads: Sendable {
    private var running: Set<DownloadID> = []

    public init() {}

    /// Returns the downloads that `message` ends, completed or failed.
    public mutating func update(with message: EngineMessage) -> [Download] {
        switch message {
        case .snapshot(let downloads, _, _):
            let ended = downloads.filter { running.contains($0.id) && hasEnded($0) }
            running = Set(downloads.filter(isRunning).map(\.id))
            return ended
        case .added(let download), .updated(let download):
            if isRunning(download) {
                running.insert(download.id)
            } else if isFinishing(download) {
                // Not over yet, or only a torrent that looks at what it has, or an archive unpacked by hand.
                return []
            } else if running.remove(download.id) != nil, hasEnded(download) {
                return [download]
            }
            return []
        case .removed(let id):
            running.remove(id)
            return []
        case .settings, .status, .lost, .stopped:
            return []
        }
    }

    private func isRunning(_ download: Download) -> Bool {
        download.state == .queued || download.state.isActive && !isFinishing(download)
    }

    private func isFinishing(_ download: Download) -> Bool {
        download.state == .checking || download.state == .processing
    }

    private func hasEnded(_ download: Download) -> Bool {
        download.state.hasFile || download.state == .failed
    }
}

extension Download {
    /// Whether the system goes on with this download while the app is suspended. Not known before
    /// the server has answered.
    public var continuesInBackground: Bool? {
        guard state.isActive else { return nil }
        // The system knows web servers, but no peers, and it unpacks nothing.
        if resumable == false || kind != .http || state == .processing { return false }
        // Credentials stay in the app, as the system may send them to the target of a redirect.
        if let components = URLComponents(string: url), components.user != nil || components.password != nil {
            return false
        }
        return resumable
    }
}
