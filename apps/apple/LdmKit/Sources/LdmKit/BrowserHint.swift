import Foundation
import Observation

/// Explains how downloads get here from the browser, until the user knows.
@MainActor
@Observable
public final class BrowserHint {
    private static let known = "KnowsBrowserDownloads"
    private static let newest = "NewestDownload"

    public private(set) var isNeeded: Bool
    @ObservationIgnored private let memory: UserDefaults

    public init(memory: UserDefaults = .standard) {
        self.memory = memory
        isNeeded = !memory.bool(forKey: Self.known)
    }

    /// Something else than this app has added `id`, now or while the app was closed, so the user knows
    /// a way to do that.
    public func addedElsewhere(_ id: DownloadID) {
        // Before the first start there may be downloads from the terminal, too.
        let newest = memory.string(forKey: Self.newest).flatMap(DownloadID.init)
        if let newest, id > newest { dismiss() }
        remember(id)
    }

    /// `id` is not news anymore.
    public func remember(_ id: DownloadID) {
        let newest = memory.string(forKey: Self.newest).flatMap(DownloadID.init) ?? 0
        memory.set(String(max(id, newest)), forKey: Self.newest)
    }

    public func dismiss() {
        memory.set(true, forKey: Self.known)
        if isNeeded { isNeeded = false }
    }
}
