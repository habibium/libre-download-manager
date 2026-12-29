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
    /// In rounds of the statistics. Other programs fill drives as well, but not from one second to the
    /// next.
    static let roundsPerSpaceCheck = 10

    public let engine: any Engine
    public let list = DownloadList()
    public private(set) var connection = EngineConnection.starting
    /// Known once the engine has answered.
    public private(set) var settings: EngineSettings?
    public private(set) var status = EngineStatus()
    /// Shown above everything else until it is answered.
    public var confirmation: Confirmation?
    /// Something went wrong; a sentence for the user.
    public var notice: String?
    /// The download to scroll to.
    public private(set) var revealed: DownloadID?
    /// For the add dialog as soon as it can be shown. Empty means a blank dialog.
    public private(set) var offer: Offer?
    /// Can be undone for a while.
    public private(set) var removal: Removal?
    /// Of all downloads, the latest known.
    public private(set) var statistics = Statistics()
    public private(set) var workload = Workload()
    public private(set) var shortage: Shortage?

    /// While nobody can see the list, progress is only kept, not drawn.
    @ObservationIgnored public var isOnScreen = true {
        didSet { if isOnScreen { drawProgress() } }
    }
    /// Set while a view of all statistics is on screen; the top of the list needs them only while
    /// something runs.
    @ObservationIgnored public var showsStatistics = false
    @ObservationIgnored public var timeToUndo = Duration.seconds(7)
    /// Where there is a trash. Otherwise the engine deletes files.
    @ObservationIgnored public var moveToTrash: ((URL) throws -> Void)?
    /// Hears about new downloads, and whether this app has added them.
    @ObservationIgnored public var appeared: ((DownloadID, _ isOwn: Bool) -> Void)?
    /// The event about a download can overtake the answer to adding it.
    @ObservationIgnored var timeToAnswer = Duration.seconds(5)

    @ObservationIgnored private var undrawn: [DownloadID: Download] = [:]
    @ObservationIgnored private var isDrawingScheduled = false
    @ObservationIgnored private var awaited: DownloadID?
    @ObservationIgnored private var addedHere: Set<DownloadID> = []
    @ObservationIgnored private var removals = 0
    @ObservationIgnored private var watcher: UUID?

    public init(engine: any Engine) {
        self.engine = engine
    }

    // MARK: Messages

    public func receive(_ message: EngineMessage) {
        switch message {
        case .snapshot(let downloads, let settings, let status):
            undrawn = [:]
            list.replaceAll(downloads)
            self.settings = settings
            self.status = status
            connection = .connected
            if let newest = downloads.last?.id, !addedHere.contains(newest) { appeared?(newest, false) }
            revealAwaited()
        case .added(let download), .updated(let download):
            if list.isMereProgress(download) {
                undrawn[download.id] = download
                scheduleDrawing()
            } else {
                undrawn[download.id] = nil
                let isNew = list[download.id] == nil
                list.upsert(download)
                if isNew { findOrigin(of: download.id) }
                revealAwaited()
            }
        case .removed(let id):
            undrawn[id] = nil
            list.remove([id])
        case .settings(let settings):
            self.settings = settings
        case .status(let status):
            self.status = status
        case .lost(let details):
            connection = .lost(title: "Cannot Reach the Download Engine", details: details, action: "Try Again")
        case .stopped:
            connection = .lost(
                title: "Download Engine Stopped", details: "The download engine was stopped", action: "Start Again")
        }
    }

    private func findOrigin(of id: DownloadID) {
        guard appeared != nil, !addedHere.contains(id) else { return }
        Task { [weak self, timeToAnswer] in
            try? await Task.sleep(for: timeToAnswer)
            guard let self, !addedHere.contains(id) else { return }
            appeared?(id, false)
        }
    }

    private func scheduleDrawing() {
        guard !isDrawingScheduled, isOnScreen else { return }
        isDrawingScheduled = true
        Task { [weak self] in
            await Beat.next()
            self?.isDrawingScheduled = false
            self?.drawProgress()
        }
    }

    private func drawProgress() {
        guard isOnScreen, !undrawn.isEmpty else { return }
        for download in undrawn.values { list.upsert(download) }
        undrawn = [:]
    }

    // MARK: Statistics

    /// Keeps the statistics up to date as long as somebody needs them. Runs until it is cancelled. Of several
    /// at the same time, only one asks the engine.
    public func watch() async {
        let id = UUID()
        defer { if watcher == id { watcher = nil } }
        var round = 0
        while !Task.isCancelled {
            if watcher == nil { watcher = id }
            if watcher == id, isOnScreen, connection == .connected {
                if list.isBusy || showsStatistics, let new = try? await engine.statistics() { statistics = new }
                let workload = Workload(list.items.lazy.map(\.download))
                if workload != self.workload { self.workload = workload }
                if round % Self.roundsPerSpaceCheck == 0 { await checkSpace() }
                round += 1
            }
            await Beat.next(after: Beat.interval)
        }
    }

    func checkSpace() async {
        let needs = Shortage.needs(of: list.items.lazy.map(\.download))
        let worst =
            needs.isEmpty ? nil : await Task.detached { Shortage.worst(needs, drive: Shortage.drive) }.value
        if worst != shortage { shortage = worst }
    }

    // MARK: Adding

    /// Asks for the add dialog. It may already be open, which then takes these as well.
    public func open(_ new: Offer = Offer()) {
        var offer = offer ?? Offer()
        offer.append(new)
        self.offer = offer
    }

    public func takeOffer() -> Offer? {
        defer { offer = nil }
        return offer
    }

    /// Offers the links in dropped or pasted text.
    @discardableResult
    public func openLinks(in text: String, otherwise complaint: String) -> Bool {
        let links = Links.find(in: text)
        if links.isEmpty { notice = complaint } else { open(Offer(links: links)) }
        return !links.isEmpty
    }

    /// Links and torrent files from another program.
    @discardableResult
    public func open(_ urls: [URL]) -> Bool {
        do throws(EngineError) {
            let offer = try Offer(urls: urls)
            if !offer.isEmpty { open(offer) }
            return !offer.isEmpty
        } catch {
            notice = error.message
            return false
        }
    }

    /// Call for every download that this app adds.
    public func added(_ id: DownloadID) {
        addedHere.insert(id)
        appeared?(id, true)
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
        list.category = nil
        if !list.filter.accepts(item.state) { list.filter = .all }
        revealed = id
    }

    public func hasRevealed() {
        revealed = nil
    }

    // MARK: Actions

    /// Those of `ids` for which `action` makes sense now, the newest first. None that were just removed.
    public func targets(of action: DownloadAction, in ids: Set<DownloadID>) -> [DownloadItem] {
        list.items.filter { ids.contains($0.id) && action.isPossible(for: $0.base) }
    }

    /// Asks first if something would be lost that cannot come back.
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
        case .startNow:
            send(targets.reversed()) { engine, id throws(EngineError) in try await engine.resume(id) }
        case .unpack:
            send(targets) { engine, id throws(EngineError) in try await engine.unpack(id) }
        case .startLater, .moveInQueue, .limitSpeed, .rename, .openUnpacked, .renewLink, .lookForVideo:
            // They need an answer, a file or another program first.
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
            hide(downloads, withFiles: false)
        case .removeWithFile:
            hide(downloads, withFiles: true)
        }
    }

    public func setSpeedLimit(_ limit: UInt64, for ids: Set<DownloadID>) {
        send(targets(of: .limitSpeed, in: ids).map(\.id)) { engine, id throws(EngineError) in
            try await engine.setSpeedLimit(id, to: limit)
        }
    }

    public func setPriority(_ priority: DownloadPriority, for ids: Set<DownloadID>) {
        changePriority(of: ids) { _ in priority }
    }

    /// For one switch per priority, as in a menu. On if all of `ids` have it.
    public subscript(priority: DownloadPriority, of ids: Set<DownloadID>) -> Bool {
        get {
            let items = targets(of: .limitSpeed, in: ids)
            return !items.isEmpty && items.allSatisfy { $0.priority == priority }
        }
        set { setPriority(priority, for: ids) }
    }

    public func raisePriority(of ids: Set<DownloadID>) {
        changePriority(of: ids, to: \.higher)
    }

    public func lowerPriority(of ids: Set<DownloadID>) {
        changePriority(of: ids, to: \.lower)
    }

    private func changePriority(of ids: Set<DownloadID>, to new: (DownloadPriority) -> DownloadPriority) {
        for (priority, items) in Dictionary(grouping: targets(of: .limitSpeed, in: ids), by: { new($0.priority) }) {
            send(items.filter { $0.priority != priority }.map(\.id)) { engine, id throws(EngineError) in
                try await engine.setPriority(id, to: priority)
            }
        }
    }

    public func pauseAll() {
        send { engine throws(EngineError) in try await engine.pauseAll() }
    }

    public func resumeAll() {
        send { engine throws(EngineError) in try await engine.resumeAll() }
    }

    /// Those that are on screen: a search or filter narrows it down.
    public func clearFinished() {
        hide(list.visible.filter { $0.state.isFinished }.map(\.download), withFiles: false)
    }

    /// Fetches a file from its beginning, for example because it has changed.
    public func startOver(_ id: DownloadID) {
        guard let download = list[id]?.download else { return }
        let run: @MainActor () -> Void = { [self] in
            send { engine throws(EngineError) in
                if download.state.canCancel { try await engine.cancel(id) }
                try await engine.resume(id)
            }
        }
        if download.downloaded > 0 { confirmation = .startingOver(download, run: run) } else { run() }
    }

    // MARK: Plans

    /// The one that counts right now for everything together; `0` for none.
    public var currentLimit: UInt64 {
        guard let settings else { return 0 }
        return status.isSlow ? settings.slowLimit : settings.speedLimit
    }

    public var banners: [PlanBanner] {
        connection == .connected
            ? PlanBanner.all(status, settings, hasWaiting: list.hasWaiting, isBusy: list.isBusy) : []
    }

    public var isSlowNow: Bool {
        get { settings?.slowNow ?? false }
        set {
            send { engine throws(EngineError) in
                _ = try await engine.updateSettings(SettingsChange { $0.slowNow = newValue })
            }
        }
    }

    public var whenDone: WhenDone {
        get { status.whenDone }
        set { send { engine throws(EngineError) in try await engine.setWhenDone(newValue) } }
    }

    /// For one switch per action, as in a menu.
    public subscript(whenDone action: WhenDone) -> Bool {
        get { whenDone == action }
        set { whenDone = newValue ? action : .nothing }
    }

    /// Everything that waits only for the hours for downloads.
    public func startWaiting() {
        perform(.startNow, on: Set(list.items.filter { $0.base.startAt == nil }.map(\.id)))
    }

    /// As soon as possible without a time.
    public func setStart(of ids: Set<DownloadID>, at time: Date?) {
        send(targets(of: .startLater, in: ids).map(\.id).reversed()) { engine, id throws(EngineError) in
            try await engine.setStart(id, at: time)
        }
    }

    /// Several of them keep their order.
    public func move(_ ids: Set<DownloadID>, to place: QueueMove) {
        // The list has the newest on top, the queue the oldest.
        let targets = targets(of: .moveInQueue, in: ids).map(\.id)
        let startsWithNewest = place == .later || place == .first
        send(startsWithNewest ? targets : targets.reversed()) { engine, id throws(EngineError) in
            try await engine.move(id, to: place)
        }
    }

    // MARK: Names, folders and links

    /// Throws why it did not work, so that a dialog can stay open.
    public func rename(_ id: DownloadID, to name: String) async throws(EngineError) {
        try await engine.relocate(id, filename: name, directory: nil)
    }

    /// Failed ones start again there if `retries`.
    public func move(_ ids: Set<DownloadID>, to directory: String, retries: Bool = false) {
        send(targets(of: .rename, in: ids).filter { $0.base.directory != directory }.map(\.id)) {
            engine, id throws(EngineError) in
            try await engine.relocate(id, filename: nil, directory: directory)
            if retries { try await engine.resume(id) }
        }
    }

    public func renew(_ id: DownloadID, with link: String) async throws(EngineError) {
        try await engine.renew(id, with: link)
    }

    /// Whether the next matching download from the browser belongs to this one.
    public func awaitLink(_ id: DownloadID, _ awaits: Bool) {
        send { engine throws(EngineError) in try await engine.awaitLink(id, awaits) }
    }

    /// Opens the add dialog with the page that came instead of a file.
    public func lookForVideo(_ id: DownloadID) {
        guard let link = list[id]?.base.pageLink else { return }
        open(Offer(links: [link], areVideos: true))
    }

    // MARK: Removing

    /// The engine only hears about it when the time to undo is over.
    private func hide(_ downloads: [Download], withFiles: Bool) {
        guard let first = downloads.first else { return }
        commitRemoval()
        let isOne = downloads.count == 1
        let title =
            switch (withFiles, moveToTrash != nil) {
            case (false, _): isOne ? "“\(first.filename)” removed" : "\(downloads.count) downloads removed"
            case (true, true):
                isOne ? "“\(first.filename)” moved to the Trash" : "\(downloads.count) files moved to the Trash"
            case (true, false): isOne ? "“\(first.filename)” deleted" : "\(downloads.count) files deleted"
            }
        let paused = downloads.filter { $0.state.canPause && $0.state != .seeding }
        send(paused.map(\.id)) { engine, id throws(EngineError) in try await engine.pause(id) }
        removals += 1
        let removal = Removal(
            id: removals, ids: Set(downloads.map(\.id)), title: title, withFiles: withFiles, paused: paused)
        self.removal = removal
        list.hidden = removal.ids
        Task { [timeToUndo] in
            try? await Task.sleep(for: timeToUndo)
            if self.removal?.id == removal.id { commitRemoval() }
        }
    }

    public func undoRemoval() {
        guard let removal else { return }
        self.removal = nil
        list.hidden = []
        let waiting = removal.paused.filter { $0.state == .queued }
        send(removal.paused.filter { $0.state != .queued }.map(\.id)) { engine, id throws(EngineError) in
            try await engine.resume(id)
        }
        // With the time they had. "Resume" would start them right now, also outside of the hours, and the engine takes
        // what is paused back into the queue only with a time that is still to come.
        for download in waiting {
            let (id, time) = (download.id, download.startAt)
            send { engine throws(EngineError) in
                try await engine.setStart(id, at: Date(timeIntervalSinceNow: 60))
                try await engine.setStart(id, at: time)
            }
        }
    }

    /// Makes the last removal final. Does not wait for the engine, so it also works while the app ends.
    public func commitRemoval() {
        guard let removal else { return }
        self.removal = nil
        let files = removal.withFiles ? removal.ids.compactMap { list[$0]?.download.file } : []
        for id in removal.ids {
            engine.post(removing: id, deleteFile: removal.withFiles && moveToTrash == nil)
        }
        // Otherwise they would come back until the engine has confirmed.
        list.remove(removal.ids)
        list.hidden = []
        guard let moveToTrash else { return }
        for file in files where FileManager.default.fileExists(atPath: file.path) {
            do {
                try moveToTrash(file)
            } catch {
                notice = "Cannot move “\(file.lastPathComponent)” to the Trash: \(error.localizedDescription)"
            }
        }
    }

    // MARK: Calls

    private func send(
        _ ids: [DownloadID],
        _ call: @escaping @Sendable (any Engine, DownloadID) async throws(EngineError) -> Void
    ) {
        if ids.isEmpty { return }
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
