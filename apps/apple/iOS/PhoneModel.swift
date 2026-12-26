import LdmKit
import LdmPhone
import Network
import Observation
import SwiftUI
import UIKit

/// The engine, the list, and what keeps downloads going while the app is suspended.
@MainActor
@Observable
final class PhoneModel {
    /// What stands beside the list, or takes its place where there is only room for one.
    enum Page: Hashable {
        case download(DownloadID)
        case statistics
    }

    private static let session = "io.github.habibium.LibreDownloadManager.downloads"

    let folders = AppFolders()
    let engine: any PhoneEngine
    let downloads: DownloadsModel
    var page: Page? {
        didSet { if let page { lastPage = page } }
    }
    /// Stays on screen while it moves out of it.
    private(set) var lastPage: Page?
    /// Which of the two is visible where there is only room for one.
    var column = NavigationSplitViewColumn.sidebar
    /// Several downloads are being chosen by hand.
    var chosen: Set<DownloadID>?
    /// The add dialog on screen.
    var form: AddForm?
    var sheet: DownloadSheet?
    /// The page whose links are being chosen.
    var linkPage: PageForm?
    let clipboard = ClipboardOffers()
    var preview: URL?
    private(set) var isOnline = true

    @ObservationIgnored private let handOver: HandOverCoordinator
    @ObservationIgnored private let deliveries: AsyncStream<Void>
    @ObservationIgnored private let network = NWPathMonitor()
    @ObservationIgnored private var ended = EndedDownloads()
    /// Running downloads that end with the app.
    @ObservationIgnored private var bound: Set<DownloadID> = []
    @ObservationIgnored private var isActive = false
    /// Tells the system that a woken app is done.
    @ObservationIgnored private var finishWaking: (() -> Void)?
    /// The system has reported everything before it said that it would.
    @ObservationIgnored private var hasDeliveredEarly = false

    init(engine: (any PhoneEngine)? = nil) {
        let engine = engine ?? EmbeddedEngine(folders: folders)
        self.engine = engine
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
            await add(SharedOffers()?.take() ?? Offer())
            await lookAtClipboard()
        }
    }

    func leaves() {
        guard isActive else { return }
        isActive = false
        hasDeliveredEarly = false
        downloads.isOnScreen = false
        // Nobody can undo it any more, and the app may never come back.
        downloads.commitRemoval()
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
        if !isActive { ended.forEach(Notifications.show) }
        switch message {
        case .snapshot(let all, _, _): bound = Set(all.filter { $0.continuesInBackground == false }.map(\.id))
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
        guard isOnline != self.isOnline else { return }
        self.isOnline = isOnline
        Task { await handOver.networkChanged(isOnline: isOnline) }
    }

    // MARK: Pages

    func show(_ page: Page) {
        self.page = page
        column = .detail
    }

    func leavePage() {
        page = nil
        column = .sidebar
    }

    func toggleChosen(_ id: DownloadID) {
        if chosen?.remove(id) == nil { chosen?.insert(id) }
    }

    // MARK: Adding

    func showOffer() {
        guard let settings = downloads.settings, let offer = downloads.takeOffer() else { return }
        clipboard.dismiss()
        if let form {
            form.add(offer)
        } else {
            form = AddForm(engine: engine, settings: settings, offer: offer)
        }
    }

    func openPageLinks() {
        guard let settings = downloads.settings else { return }
        linkPage = PageForm(engine: engine, settings: settings)
    }

    /// The system tells whether there is a link, but asks the user before the app may read it.
    private func lookAtClipboard() async {
        let clipboard = UIPasteboard.general
        guard isActive, downloads.offer == nil, form == nil, self.clipboard.isNews(clipboard.changeCount) else {
            return
        }
        let found = try? await clipboard.detectedPatterns(for: [\.probableWebURL])
        if found?.isEmpty == false { self.clipboard.considerHidden() }
    }

    func added(_ ids: [DownloadID]) {
        ids.forEach(downloads.added)
        if let newest = ids.last { downloads.reveal(newest) }
        Task { await Notifications.askForPermission() }
    }

    /// Adds links that the user has already confirmed elsewhere, so only failures need the dialog.
    /// Torrents do in any case, to choose their files.
    func add(_ offer: Offer) async {
        if offer.isEmpty { return }
        while downloads.settings == nil {
            guard isActive else { return downloads.open(offer) }
            try? await Task.sleep(for: .milliseconds(100))
        }
        guard offer.torrents.isEmpty, !offer.links.contains(where: { Links.isTorrent($0) }) else {
            return downloads.open(offer)
        }
        let form = AddForm(engine: engine, settings: downloads.settings!, offer: offer)
        let result = await form.submit(asks: false)
        added(result.added)
        if !result.isDone, self.form == nil { self.form = form }
    }
}

extension PhoneModel: DownloadHost {
    func chooseFolder(for ids: Set<DownloadID>, retries: Bool) {
        sheet = .folder(FolderForm(ids: ids, folders: folders))
    }

    func openUnpacked(_ id: DownloadID) {
        guard let folder = downloads.list[id]?.base.unpacked else { return }
        // Shows it in the Files app.
        let place = URLComponents(string: "shareddocuments:").flatMap { address in
            var address = address
            address.path = folder
            return address.url
        }
        guard let place else { return }
        UIApplication.shared.open(place) { [downloads, name = folderName(folder)] isOpen in
            if !isOpen { downloads.notice = "You find it in the Files app under \(name)" }
        }
    }

    func open(_ ids: Set<DownloadID>) {
        guard let download = downloads.targets(of: .removeWithFile, in: ids).first?.download else { return }
        if FileManager.default.fileExists(atPath: download.file.path) {
            preview = download.file
        } else if download.unpacked != nil {
            openUnpacked(download.id)
        } else {
            downloads.notice = "“\(download.filename)” has been moved or deleted"
        }
    }

    func showFiles(of ids: Set<DownloadID>) { open(ids) }

    func freeUpSpace() {
        // There is no link to that page.
        downloads.notice = """
            Remove finished files here, or open the Settings app and choose General, \
            \(UIDevice.current.model) Storage, to see what takes up the space
            """
    }

    func openPage(_ link: String) {
        if let url = URL(string: link) { UIApplication.shared.open(url) }
    }

    func copy(_ text: String) {
        UIPasteboard.general.string = text
        clipboard.ignore(UIPasteboard.general.changeCount)
    }

    func note(on download: Download) -> String? {
        if !isOnline, download.state == .queued { return "Waiting for a network" }
        return download.continuesInBackground == false ? "Continues only while this app is open" : nil
    }

    func folderName(_ path: String) -> String {
        let below = path.replacing(folders.documents.path, with: "", maxReplacements: 1).drop { $0 == "/" }
        return below.isEmpty ? Self.appName : "\(Self.appName)/\(below)"
    }

    /// The name of the app's folder in the Files app.
    static let appName = Bundle.main.infoDictionary?["CFBundleDisplayName"] as? String ?? "Files"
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
