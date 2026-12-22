import LdmKit
import LdmPhone
import Network
import Observation
import UIKit

/// The engine, the list, and what keeps downloads going while the app is suspended.
@MainActor
@Observable
final class PhoneModel {
    private static let session = "io.github.habibium.LibreDownloadManager.downloads"

    let folders = AppFolders()
    let engine: EmbeddedEngine
    let downloads: DownloadsModel
    /// The add dialog on screen.
    var form: AddForm?

    @ObservationIgnored private let handOver: HandOverCoordinator
    @ObservationIgnored private let deliveries: AsyncStream<Void>
    @ObservationIgnored private let network = NWPathMonitor()
    @ObservationIgnored private var ended = EndedDownloads()
    @ObservationIgnored private var offlineFailures = OfflineFailures()
    /// Running downloads that end with the app.
    @ObservationIgnored private var bound: Set<DownloadID> = []
    @ObservationIgnored private var isActive = false
    /// Tells the system that a woken app is done.
    @ObservationIgnored private var finishWaking: (() -> Void)?
    /// The system has reported everything before it said that it would.
    @ObservationIgnored private var hasDeliveredEarly = false

    init() {
        engine = EmbeddedEngine(folders: folders)
        downloads = DownloadsModel(engine: engine)
        let inbox = PieceInbox(folder: folders.pieces)
        let (deliveries, delivered) = AsyncStream.makeStream(of: Void.self)
        self.deliveries = deliveries
        // Has to exist before the system reports to it, right after the launch.
        let downloader = SessionDownloader(
            configuration: SessionDownloader.background(identifier: Self.session), inbox: inbox,
            allDelivered: { delivered.yield() })
        handOver = HandOverCoordinator(engine: engine, downloader: downloader, inbox: inbox)
    }

    func start() {
        network.pathUpdateHandler = { [weak self] path in
            let isOnline = path.status == .satisfied
            Task { @MainActor in self?.networkChanged(isOnline: isOnline) }
        }
        network.start(queue: .main)
        Task {
            for await _ in deliveries { await wake() }
        }
        connect()
    }

    /// Opens the engine, also again after that has failed.
    func connect() {
        Task { await engine.start { self.receive($0) } }
    }

    // MARK: On and off the screen

    func becameActive() {
        guard !isActive else { return }
        isActive = true
        downloads.isOnScreen = true
        updateIdleTimer()
        Task {
            await handOver.comeBack()
            await add(SharedLinks()?.take() ?? [])
        }
    }

    func leaves() {
        guard isActive else { return }
        isActive = false
        hasDeliveredEarly = false
        downloads.isOnScreen = false
        let time = BackgroundTime(name: "Hand over downloads")
        Task {
            await handOver.leave()
            // What cannot be handed over gets the rest of the time.
            while !bound.isEmpty, !isActive, !time.isOver { try? await Task.sleep(for: .seconds(1)) }
            time.end()
        }
    }

    func systemHasFetched(done: @escaping () -> Void) {
        finishWaking = done
        if hasDeliveredEarly { Task { await wake() } }
    }

    private func wake() async {
        guard let done = finishWaking else {
            hasDeliveredEarly = true
            return
        }
        finishWaking = nil
        hasDeliveredEarly = false
        if !isActive { await handOver.wake() }
        done()
    }

    // MARK: Engine

    private func receive(_ message: EngineMessage) {
        let ended = ended.update(with: message)
        offlineFailures.add(ended)
        if !isActive { ended.forEach(Notifications.show) }
        switch message {
        case .snapshot(let all, _): bound = Set(all.filter { $0.continuesInBackground == false }.map(\.id))
        case .added(let download), .updated(let download):
            if download.continuesInBackground == false {
                bound.insert(download.id)
            } else {
                bound.remove(download.id)
            }
        case .removed(let id): bound.remove(id)
        default: break
        }
        updateIdleTimer()
        downloads.receive(message)
    }

    /// Locking the phone would end these downloads.
    private func updateIdleTimer() {
        let staysOn = isActive && !bound.isEmpty
        if UIApplication.shared.isIdleTimerDisabled != staysOn { UIApplication.shared.isIdleTimerDisabled = staysOn }
    }

    private func networkChanged(isOnline: Bool) {
        let waiting = offlineFailures.networkChanged(isOnline: isOnline)
        if !waiting.isEmpty { downloads.perform(.resume, on: waiting) }
    }

    // MARK: Adding

    func showOffer() {
        guard let settings = downloads.settings, let links = downloads.takeOfferedLinks() else { return }
        if let form {
            form.add(links)
        } else {
            form = AddForm(engine: engine, settings: settings, links: links)
        }
    }

    func added(_ newest: DownloadID?) {
        if let newest { downloads.reveal(newest) }
        Task { await Notifications.askForPermission() }
    }

    /// Adds links that the user has already confirmed elsewhere, so only failures need the dialog.
    func add(_ links: [String]) async {
        guard !links.isEmpty else { return }
        while downloads.settings == nil {
            guard isActive else { return downloads.offer(links) }
            try? await Task.sleep(for: .milliseconds(100))
        }
        let form = AddForm(engine: engine, settings: downloads.settings!, links: links)
        let result = await form.submit()
        added(result.newest)
        if !result.isDone, self.form == nil { self.form = form }
    }
}

/// Keeps the app running for a while after it has left the screen.
@MainActor
private final class BackgroundTime {
    private(set) var isOver = false
    private var task = UIBackgroundTaskIdentifier.invalid

    init(name: String) {
        task = UIApplication.shared.beginBackgroundTask(withName: name) { [weak self] in self?.end() }
    }

    func end() {
        isOver = true
        guard task != .invalid else { return }
        UIApplication.shared.endBackgroundTask(task)
        task = .invalid
    }
}
