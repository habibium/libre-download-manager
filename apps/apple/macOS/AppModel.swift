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

    let engine: DaemonEngine
    let downloads: DownloadsModel
    let browsers = BrowserSetup()
    let terminal = TerminalSetup()
    let browserHint = BrowserHint()

    var selection: Set<DownloadID> = []
    var preview: URL?
    /// The downloads whose speed limit is being edited.
    var limited: SpeedLimitForm?
    var isChoosingFolder = false
    var settingsTab = SettingsTab.general
    var panel = UserDefaults.standard.string(forKey: panelKey).flatMap(Panel.init) ?? .details {
        didSet { UserDefaults.standard.set(panel.rawValue, forKey: Self.panelKey) }
    }
    /// The one to put into another folder.
    @ObservationIgnored private var moving: DownloadID?

    init() {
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
        if let moving { downloads.move(moving, to: folder) }
        moving = nil
    }

    // MARK: Links

    func addFromClipboard() {
        let text = NSPasteboard.general.string(forType: .string) ?? ""
        downloads.openLinks(in: text, otherwise: "There is no link in the clipboard")
    }

    /// Links to suggest in the add dialog, unless reading them would make the system ask the user.
    static var suggestedLinks: [String] {
        if #available(macOS 15.4, *), NSPasteboard.general.accessBehavior != .alwaysAllow { return [] }
        return NSPasteboard.general.string(forType: .string).flatMap(Links.only) ?? []
    }
}

extension AppModel: DownloadHost {
    private static let storageSettings = URL(string: "x-apple.systempreferences:com.apple.settings.Storage")!

    var canChooseFolder: Bool { true }

    func open(_ ids: Set<DownloadID>) {
        let files = finished(in: ids)
        Task {
            for download in files where isThere(download) {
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

    private func open(folder: URL) {
        if !NSWorkspace.shared.open(folder) {
            downloads.notice = "The folder “\(folder.lastPathComponent)” has been moved or deleted"
        }
    }

    func limitSpeed(of ids: Set<DownloadID>) {
        limited = SpeedLimitForm(downloads.targets(of: .limitSpeed, in: ids))
    }

    func chooseFolder(for id: DownloadID) {
        moving = id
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
    }
}
