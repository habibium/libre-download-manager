import AppKit
import LdmDaemon
import LdmKit
import Observation

/// What the window, the menus and the settings share.
@MainActor
@Observable
final class AppModel {
    /// What is beside the list.
    enum Panel: String {
        case none
        case details
        case statistics
    }

    private static let panelKey = "Panel"
    private static let menuBarKey = "ShowsMenuBarItem"

    let engine: DaemonEngine
    let downloads: DownloadsModel
    let browsers = BrowserSetup()
    let terminal = TerminalSetup()
    let browserHint: BrowserHint
    let clipboard: ClipboardOffers
    @ObservationIgnored private let memory: UserDefaults

    var selection: Set<DownloadID> = []
    var preview: URL?
    var sheet: DownloadSheet?
    /// The page whose links are being chosen.
    var page: PageForm?
    var isChoosingFolder = false
    var settingsTab = SettingsTab.general
    /// Set by a view, because only views can open the settings.
    @ObservationIgnored var showSettings: (() -> Void)?
    var showsMenuBarItem: Bool {
        didSet {
            memory.set(showsMenuBarItem, forKey: Self.menuBarKey)
            watchForMenuBar()
        }
    }
    /// The window watches as well, but it may be closed.
    @ObservationIgnored private var watching: Task<Void, Never>?
    var panel: Panel {
        didSet { memory.set(panel.rawValue, forKey: Self.panelKey) }
    }
    /// Those to put into another folder.
    @ObservationIgnored private var moving: (ids: Set<DownloadID>, retries: Bool) = ([], false)

    init(memory: UserDefaults = .standard) {
        self.memory = memory
        browserHint = BrowserHint(memory: memory)
        clipboard = ClipboardOffers(memory: memory)
        showsMenuBarItem = memory.bool(forKey: Self.menuBarKey)
        panel = memory.string(forKey: Self.panelKey).flatMap(Panel.init) ?? .details
        // An engine of another version is replaced, except the one of UI tests that only pretends.
        let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String
        engine = DaemonEngine(version: UserDefaults.standard.bool(forKey: "LDMAnyEngine") ? nil : version)
        downloads = DownloadsModel(engine: engine)
        // For UI tests, which are slower than people.
        let secondsToUndo = UserDefaults.standard.integer(forKey: "LDMSecondsToUndo")
        if secondsToUndo > 0 { downloads.timeToUndo = .seconds(secondsToUndo) }
        downloads.moveToTrash = { try FileManager.default.trashItem(at: $0, resultingItemURL: nil) }
        downloads.appeared = { [browserHint] id, isOwn in
            if isOwn { browserHint.remember(id) } else { browserHint.addedElsewhere(id) }
        }
    }

    func start() {
        engine.start { [downloads] in downloads.receive($0) }
        browsers.update()
        terminal.repair()
        watchForMenuBar()
    }

    private func watchForMenuBar() {
        watching?.cancel()
        watching = showsMenuBarItem ? Task { [downloads] in await downloads.watch() } : nil
    }

    func reconnectIfLost() {
        if case .lost = downloads.connection { engine.retryNow() }
    }

    func quitAndStop() {
        downloads.commitRemoval()
        Task {
            do throws(EngineError) {
                try await engine.shutDown()
                NSApp.terminate(nil)
            } catch {
                downloads.notice = error.message
            }
        }
    }

    /// The last things to tell the engine.
    func finish() {
        downloads.commitRemoval()
        engine.finish()
    }

    // MARK: Beside the list

    /// Without downloads there are no details, so the list gets all the room.
    var showsPanel: Bool {
        get { panel == .statistics || panel == .details && !downloads.list.isEmpty }
        set { if newValue != showsPanel { panel = newValue ? .details : .none } }
    }
    var showsDetails: Bool {
        get { panel == .details }
        set { panel = newValue ? .details : .none }
    }
    var showsStatistics: Bool {
        get { panel == .statistics }
        set { panel = newValue ? .statistics : .none }
    }

    // MARK: Files

    private func finished(in ids: Set<DownloadID>) -> [Download] {
        downloads.targets(of: .removeWithFile, in: ids).map(\.download)
    }

    /// Double-click or Return on a row.
    func activate(_ ids: Set<DownloadID>) {
        if !finished(in: ids).isEmpty {
            open(ids)
        } else if !downloads.targets(of: .pause, in: ids).isEmpty {
            downloads.perform(.pause, on: ids)
        } else {
            downloads.perform(.resume, on: ids)
        }
    }

    /// Returns whether there was anything to show or hide.
    func togglePreview() -> Bool {
        if preview != nil {
            preview = nil
            return true
        }
        guard let download = finished(in: selection).first else { return false }
        if isThere(download) { preview = download.file }
        return true
    }

    private func isThere(_ download: Download) -> Bool {
        if FileManager.default.fileExists(atPath: download.file.path) { return true }
        downloads.notice = "“\(download.filename)” has been moved or deleted"
        return false
    }

    /// Continues what `chooseFolder` has begun.
    func move(to folder: String) {
        downloads.move(moving.ids, to: folder, retries: moving.retries)
        moving = ([], false)
    }

    // MARK: Links

    func addFromClipboard() {
        let text = NSPasteboard.general.string(forType: .string) ?? ""
        downloads.openLinks(in: text, otherwise: "There is no link in the clipboard")
    }

    /// Looks at the clipboard only when the window has just got the focus.
    func windowGotFocus() {
        let clipboard = NSPasteboard.general
        guard downloads.connection == .connected, downloads.offer == nil, self.clipboard.isNews(clipboard.changeCount)
        else { return }
        Task {
            if Self.mayReadClipboard {
                await self.clipboard.consider(clipboard.string(forType: .string) ?? "", for: downloads)
            } else if #available(macOS 15.4, *), await Self.isLinkInClipboard() {
                self.clipboard.considerHidden()
            }
        }
    }

    /// The system tells this much without asking the user.
    @available(macOS 15.4, *)
    private nonisolated static func isLinkInClipboard() async -> Bool {
        let found = try? await NSPasteboard.general.detectedPatterns(for: [\.probableWebURL])
        return found?.isEmpty == false
    }

    /// Otherwise the system would ask the user.
    private static var mayReadClipboard: Bool {
        if #available(macOS 15.4, *) { NSPasteboard.general.accessBehavior == .alwaysAllow } else { true }
    }

    func openPageLinks() {
        guard let settings = downloads.settings else { return }
        page = PageForm(engine: engine, settings: settings)
    }

    /// Links to suggest in the add dialog, unless reading them would make the system ask the user.
    static var suggestedLinks: [String] {
        mayReadClipboard ? NSPasteboard.general.string(forType: .string).flatMap(Links.only) ?? [] : []
    }
}

extension AppModel: DownloadHost {
    private static let storageSettings = URL(string: "x-apple.systempreferences:com.apple.settings.Storage")!

    func open(_ ids: Set<DownloadID>) {
        let files = finished(in: ids)
        Task {
            for download in files {
                // The archive may be gone once its content is there.
                if download.unpacked != nil, !FileManager.default.fileExists(atPath: download.file.path) {
                    openUnpacked(download.id)
                    continue
                }
                guard isThere(download) else { continue }
                do {
                    _ = try await NSWorkspace.shared.open(download.file, configuration: .init())
                } catch {
                    downloads.notice = error.localizedDescription
                }
            }
        }
    }

    /// Opens just the folder if the files are gone.
    func showFiles(of ids: Set<DownloadID>) {
        let files = finished(in: ids).map(\.file)
        let existing = files.filter { FileManager.default.fileExists(atPath: $0.path) }
        if !existing.isEmpty {
            NSWorkspace.shared.activateFileViewerSelecting(existing)
        } else if let folder = files.first?.deletingLastPathComponent() {
            open(folder: folder)
        }
    }

    func openFolder(of id: DownloadID) {
        guard let download = downloads.list[id]?.download else { return }
        if FileManager.default.fileExists(atPath: download.file.path) {
            NSWorkspace.shared.activateFileViewerSelecting([download.file])
        } else {
            open(folder: URL(filePath: download.directory, directoryHint: .isDirectory))
        }
    }

    func openUnpacked(_ id: DownloadID) {
        if let folder = downloads.list[id]?.base.unpacked {
            open(folder: URL(filePath: folder, directoryHint: .isDirectory))
        }
    }

    func openSettings(_ tab: SettingsTab) {
        settingsTab = tab
        showSettings?()
    }

    private func open(folder: URL) {
        // Strangers may have named it, and "Course.app" would be started instead of shown.
        if NSWorkspace.shared.isFilePackage(atPath: folder.path) {
            NSWorkspace.shared.activateFileViewerSelecting([folder])
        } else if !NSWorkspace.shared.open(folder) {
            downloads.notice = "The folder “\(folder.lastPathComponent)” has been moved or deleted"
        }
    }

    func chooseFolder(for ids: Set<DownloadID>, retries: Bool) {
        moving = (ids, retries)
        isChoosingFolder = true
    }

    func freeUpSpace() {
        if !NSWorkspace.shared.open(Self.storageSettings) {
            downloads.notice = "Empty the Trash or move large files to another drive"
        }
    }

    func openPage(_ link: String) {
        if let url = URL(string: link) { NSWorkspace.shared.open(url) }
    }

    func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        clipboard.ignore(NSPasteboard.general.changeCount)
    }
}
