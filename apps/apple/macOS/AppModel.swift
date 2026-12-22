import AppKit
import LdmDaemon
import LdmKit
import Observation

/// What the window, the menus and the settings share.
@MainActor
@Observable
final class AppModel {
    let engine: DaemonEngine
    let downloads: DownloadsModel
    let browsers = BrowserSetup()
    let terminal = TerminalSetup()

    var selection: Set<DownloadID> = []
    var preview: URL?
    /// The downloads whose speed limit is being edited.
    var limited: SpeedLimitForm?

    init() {
        engine = DaemonEngine(version: Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String)
        downloads = DownloadsModel(engine: engine)
        downloads.moveToTrash = { files in _ = try await NSWorkspace.shared.recycle(files) }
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
        Task {
            do throws(EngineError) {
                try await engine.shutDown()
                NSApp.terminate(nil)
            } catch {
                downloads.notice = error.message
            }
        }
    }

    // MARK: Files

    func completed(in ids: Set<DownloadID>) -> [Download] {
        downloads.targets(of: .deleteFile, in: ids).map(\.download)
    }

    /// Double-click or Return on a row.
    func activate(_ ids: Set<DownloadID>) {
        if !completed(in: ids).isEmpty {
            open(ids)
        } else if !downloads.targets(of: .pause, in: ids).isEmpty {
            downloads.perform(.pause, on: ids)
        } else {
            downloads.perform(.resume, on: ids)
        }
    }

    func open(_ ids: Set<DownloadID>) {
        let files = completed(in: ids)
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
    func showInFinder(_ ids: Set<DownloadID>) {
        let files = completed(in: ids).map(\.file)
        let existing = files.filter { FileManager.default.fileExists(atPath: $0.path) }
        if !existing.isEmpty {
            NSWorkspace.shared.activateFileViewerSelecting(existing)
        } else if let folder = files.first?.deletingLastPathComponent(), !NSWorkspace.shared.open(folder) {
            downloads.notice = "The folder “\(folder.lastPathComponent)” has been moved or deleted"
        }
    }

    /// Returns whether there was anything to show or hide.
    func togglePreview() -> Bool {
        if preview != nil {
            preview = nil
            return true
        }
        guard let download = completed(in: selection).first else { return false }
        if isThere(download) { preview = download.file }
        return true
    }

    private func isThere(_ download: Download) -> Bool {
        if FileManager.default.fileExists(atPath: download.file.path) { return true }
        downloads.notice = "“\(download.filename)” has been moved or deleted"
        return false
    }

    // MARK: Links

    func copyLinks(of ids: Set<DownloadID>) {
        let links = downloads.targets(of: .remove, in: ids).map(\.download.url)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(links.joined(separator: "\n"), forType: .string)
    }

    func addLinksFromClipboard() {
        let text = NSPasteboard.general.string(forType: .string) ?? ""
        downloads.offerLinks(in: text, otherwise: "There is no web link in the clipboard")
    }

    /// Links to suggest in the add dialog, unless reading them would make the system ask the user.
    static var suggestedLinks: [String] {
        if #available(macOS 15.4, *), NSPasteboard.general.accessBehavior != .alwaysAllow { return [] }
        return NSPasteboard.general.string(forType: .string).flatMap(Links.only) ?? []
    }

    func limitSpeed(of ids: Set<DownloadID>) {
        let items = downloads.targets(of: .limitSpeed, in: ids)
        guard let first = items.first else { return }
        limited = SpeedLimitForm(
            ids: Set(items.map(\.id)), title: items.count == 1 ? first.filename : "\(items.count) downloads",
            limit: first.download.speedLimit)
    }
}
