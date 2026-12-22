import Foundation
import Observation

public enum EngineConnection: Sendable, Equatable {
    /// No answer yet, and none refused either.
    case starting
    case connected
    /// `action` is the label of the button that connects again.
    case lost(title: String, details: String, action: String)
}

/// Everything the main window or screen shows and does.
@MainActor
@Observable
public final class DownloadsModel {
    /// Progress of all downloads is drawn together, at about the rate the engine reports it.
    static let progressInterval = Duration.milliseconds(250)

    public let engine: any Engine
    public let list = DownloadList()
    public private(set) var connection = EngineConnection.starting
    /// Known once the engine has answered.
    public private(set) var settings: EngineSettings?
    /// Shown above everything else until it is answered.
    public var confirmation: Confirmation?
    /// Something went wrong; a sentence for the user.
    public var notice: String?
    /// The download to scroll to.
    public private(set) var revealed: DownloadID?
    /// Links to offer in the add dialog as soon as it can be shown. Empty means a blank dialog.
    public private(set) var offeredLinks: [String]?
    /// While nobody can see the list, progress is only kept, not drawn.
    @ObservationIgnored public var isOnScreen = true {
        didSet { if isOnScreen { drawProgress() } }
    }
    /// Replaces permanent deletion on systems with a trash.
    @ObservationIgnored public var moveToTrash: (([URL]) async throws -> Void)?

    @ObservationIgnored private var undrawn: [DownloadID: Download] = [:]
    @ObservationIgnored private var isDrawingScheduled = false
    @ObservationIgnored private var awaited: DownloadID?

    public init(engine: any Engine) {
        self.engine = engine
    }

    // MARK: Messages

    public func receive(_ message: EngineMessage) {
        switch message {
        case .snapshot(let downloads, let settings):
            undrawn = [:]
            list.replaceAll(downloads)
            self.settings = settings
            connection = .connected
            revealAwaited()
        case .added(let download), .updated(let download):
            if list.isMereProgress(download) {
                undrawn[download.id] = download
                scheduleDrawing()
            } else {
                undrawn[download.id] = nil
                list.upsert(download)
                revealAwaited()
            }
        case .removed(let id):
            undrawn[id] = nil
            list.remove(id)
        case .settings(let settings):
            self.settings = settings
        case .lost(let details):
            connection = .lost(title: "Cannot Reach the Download Engine", details: details, action: "Try Again")
        case .stopped:
            connection = .lost(
                title: "Download Engine Stopped", details: "The download engine was stopped", action: "Start Again")
        }
    }

    private func scheduleDrawing() {
        guard !isDrawingScheduled, isOnScreen else { return }
        isDrawingScheduled = true
        Task { [weak self] in
            try? await Task.sleep(for: Self.progressInterval)
            self?.isDrawingScheduled = false
            self?.drawProgress()
        }
    }

    private func drawProgress() {
        guard isOnScreen, !undrawn.isEmpty else { return }
        for download in undrawn.values { list.upsert(download) }
        undrawn = [:]
    }

    // MARK: Adding

    /// Asks for the add dialog. With links it may already be open, which then takes them.
    public func offer(_ links: [String]) {
        offeredLinks = Links.unique((offeredLinks ?? []) + links)
    }

    public func takeOfferedLinks() -> [String]? {
        defer { offeredLinks = nil }
        return offeredLinks
    }

    /// Offers the links in dropped or pasted text.
    @discardableResult
    public func offerLinks(in text: String, otherwise complaint: String) -> Bool {
        let links = Links.find(in: text)
        if links.isEmpty {
            notice = complaint
        } else {
            offer(links)
        }
        return !links.isEmpty
    }

    /// Brings a download on screen. Its event comes over another connection than the answer to
    /// adding it, so it may not be in the list yet.
    public func reveal(_ id: DownloadID) {
        awaited = id
        revealAwaited()
    }

    private func revealAwaited() {
        guard let id = awaited, let item = list[id] else { return }
        awaited = nil
        list.search = ""
        if !list.filter.accepts(item.state) { list.filter = .all }
        revealed = id
    }

    public func hasRevealed() {
        revealed = nil
    }

    // MARK: Actions

    /// Those of `ids` for which `action` makes sense now.
    public func targets(of action: DownloadAction, in ids: Set<DownloadID>) -> [DownloadItem] {
        ids.compactMap { list[$0] }.filter { action.isPossible(in: $0.state) }.sorted { $0.id > $1.id }
    }

    /// Asks first if something would be lost.
    public func perform(_ action: DownloadAction, on ids: Set<DownloadID>) {
        let downloads = targets(of: action, in: ids).map(\.download)
        guard !downloads.isEmpty else { return }
        let targets = downloads.map(\.id)
        switch action {
        case .pause:
            send(targets) { engine, id throws(EngineError) in try await engine.pause(id) }
        case .resume:
            // In the order in which they were added.
            send(targets.reversed()) { engine, id throws(EngineError) in try await engine.resume(id) }
        case .limitSpeed:
            break
        case .cancel:
            let run: @MainActor () -> Void = { [self] in
                send(targets) { engine, id throws(EngineError) in try await engine.cancel(id) }
            }
            if downloads.contains(where: { $0.downloaded > 0 }) {
                confirmation = .cancelling(downloads, run: run)
            } else {
                run()
            }
        case .remove:
            let run: @MainActor () -> Void = { [self] in
                send(targets) { engine, id throws(EngineError) in try await engine.remove(id, deleteFile: false) }
            }
            if downloads.contains(where: { !$0.state.isFinished || $0.hasPartialData }) {
                confirmation = .removing(downloads, run: run)
            } else {
                run()
            }
        case .deleteFile:
            if let moveToTrash {
                trash(downloads, with: moveToTrash)
                return
            }
            confirmation = .deletingFiles(of: downloads) { [self] in
                send(targets) { engine, id throws(EngineError) in try await engine.remove(id, deleteFile: true) }
            }
        }
    }

    public func setSpeedLimit(_ limit: UInt64, for ids: Set<DownloadID>) {
        send(targets(of: .limitSpeed, in: ids).map(\.id)) { engine, id throws(EngineError) in
            try await engine.setSpeedLimit(id, to: limit)
        }
    }

    public func pauseAll() {
        send { engine throws(EngineError) in try await engine.pauseAll() }
    }

    public func resumeAll() {
        send { engine throws(EngineError) in try await engine.resumeAll() }
    }

    public func clearFinished() {
        let run: @MainActor () -> Void = { [self] in
            send { engine throws(EngineError) in try await engine.clearFinished() }
        }
        if list.items.contains(where: { $0.download.hasPartialData }) {
            confirmation = .clearing(run: run)
        } else {
            run()
        }
    }

    private func trash(_ downloads: [Download], with moveToTrash: @escaping ([URL]) async throws -> Void) {
        Task {
            do {
                let existing = downloads.map(\.file).filter { FileManager.default.fileExists(atPath: $0.path) }
                if !existing.isEmpty { try await moveToTrash(existing) }
            } catch {
                notice = error.localizedDescription
                return
            }
            send(downloads.map(\.id)) { engine, id throws(EngineError) in
                try await engine.remove(id, deleteFile: false)
            }
        }
    }

    private func send(
        _ ids: [DownloadID],
        _ call: @escaping @Sendable (any Engine, DownloadID) async throws(EngineError) -> Void
    ) {
        send { engine throws(EngineError) in
            var failure: EngineError?
            for id in ids {
                do throws(EngineError) {
                    try await call(engine, id)
                } catch {
                    failure = failure ?? error
                }
            }
            if let failure { throw failure }
        }
    }

    private func send(_ call: @escaping @Sendable (any Engine) async throws(EngineError) -> Void) {
        Task {
            do throws(EngineError) {
                try await call(engine)
            } catch {
                notice = error.message
            }
        }
    }
}
