import LdmKit
import SwiftUI

/// What only an app of a certain system can do with downloads.
@MainActor
protocol DownloadHost: AnyObject {
    var downloads: DownloadsModel { get }
    var canChooseFolder: Bool { get }
    func open(_ ids: Set<DownloadID>)
    /// On the Mac in the Finder, elsewhere as a preview with everything that can be done with it.
    func showFiles(of ids: Set<DownloadID>)
    #if os(macOS)
        func openFolder(of id: DownloadID)
    #endif
    func limitSpeed(of ids: Set<DownloadID>)
    func chooseFolder(for id: DownloadID)
    func freeUpSpace()
    /// Something to know about a running download on this system.
    func note(on download: Download) -> String?
    /// The folder of a download in words that the user knows.
    func folderName(_ path: String) -> String
    func openPage(_ link: String)
    func copy(_ text: String)
}

extension DownloadHost {
    func note(on download: Download) -> String? { nil }
    func folderName(_ path: String) -> String { FileManager.default.displayName(atPath: path) }

    func take(_ step: Advice.Step, for id: DownloadID) {
        switch step {
        case .retry: downloads.perform(.resume, on: [id])
        case .startOver: downloads.startOver(id)
        case .chooseFolder: chooseFolder(for: id)
        case .freeSpace: freeUpSpace()
        case .openPage: if let link = downloads.list[id]?.download.url { openPage(link) }
        }
    }

    func copyLinks(of ids: Set<DownloadID>) {
        copy(downloads.targets(of: .remove, in: ids).map(\.download.url).filter { !$0.isEmpty }.joined(separator: "\n"))
    }
}

/// The action that is always in reach, in the list as an icon and in the details with its name.
struct MainButton: View {
    let item: DownloadItem
    let host: any DownloadHost

    var body: some View {
        switch item.state {
        case .completed, .seeding:
            #if os(macOS)
                button("Show in Finder", "magnifyingglass") { host.showFiles(of: [item.id]) }
            #else
                ShareLink(item: item.download.file)
            #endif
        case .paused:
            button("Resume", "play.fill") { host.downloads.perform(.resume, on: [item.id]) }
        case .cancelled:
            button(item.state.resumeLabel, "arrow.clockwise") { host.downloads.perform(.resume, on: [item.id]) }
        case .failed:
            let step = item.download.advice(canChooseFolder: host.canChooseFolder).steps[0]
            button(step.title, step.symbol) { host.take(step, for: item.id) }
        default:
            button("Pause", "pause.fill") { host.downloads.perform(.pause, on: [item.id]) }
        }
    }

    private func button(_ title: String, _ symbol: String, action: @escaping @MainActor () -> Void) -> some View {
        Button(title, systemImage: symbol, action: action).help(title)
    }
}
