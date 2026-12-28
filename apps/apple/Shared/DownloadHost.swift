import LdmKit
import SwiftUI

/// What only an app of a certain system can do with downloads.
@MainActor
protocol DownloadHost: AnyObject {
    var downloads: DownloadsModel { get }
    /// The question about downloads that is being answered.
    var sheet: DownloadSheet? { get set }
    func open(_ ids: Set<DownloadID>)
    /// On the Mac in the Finder, elsewhere as a preview with everything that can be done with it.
    func showFiles(of ids: Set<DownloadID>)
    /// The content of an archive.
    func openUnpacked(_ id: DownloadID)
    #if os(macOS)
        func openFolder(of id: DownloadID)
        func openSettings(_ tab: SettingsTab)
    #endif
    /// Failed ones start again there if `retries`.
    func chooseFolder(for ids: Set<DownloadID>, retries: Bool)
    func freeUpSpace()
    /// Something to know about a running download on this system.
    func note(on download: Download) -> String?
    /// The folder of a download in words that the user knows.
    func folderName(_ path: String) -> String
    func openPage(_ link: String)
    func copy(_ text: String)
}

extension DownloadHost {
    var abilities: Abilities { downloads.engine.abilities }

    func note(on download: Download) -> String? { nil }
    func folderName(_ path: String) -> String { FileManager.default.displayName(atPath: path) }

    func take(_ step: Advice.Step, for id: DownloadID) {
        guard let download = downloads.list[id]?.download else { return }
        switch step {
        case .retry: downloads.perform(.resume, on: [id])
        case .startOver: downloads.startOver(id)
        case .chooseFolder: chooseFolder(for: [id], retries: true)
        case .freeSpace: freeUpSpace()
        case .openPage: openPage(download.pageToOpen)
        case .newLink:
            downloads.awaitLink(id, true)
            openPage(download.pageToOpen)
        case .stopWaiting: downloads.awaitLink(id, false)
        case .enterLink: enterLink(for: id)
        case .addLogin:
            sheet = .login(LoginFields(host: LoginFields(host: download.url).site ?? "", download: id))
        case .getPrograms:
            #if os(macOS)
                openSettings(.videos)
            #endif
        case .checkProxy:
            #if os(macOS)
                openSettings(.network)
            #endif
        }
    }

    func limitSpeed(of ids: Set<DownloadID>) {
        sheet = SpeedLimitForm(downloads.targets(of: .limitSpeed, in: ids)).map(DownloadSheet.limit)
    }

    func rename(_ id: DownloadID) {
        sheet = downloads.targets(of: .rename, in: [id]).first.map { .name(NameForm($0.base)) }
    }

    func enterLink(for id: DownloadID) {
        sheet = downloads.list[id].map { .link(LinkForm($0.base)) }
    }

    func planStart(of ids: Set<DownloadID>) {
        sheet = StartForm(downloads.targets(of: .startLater, in: ids).map(\.base)).map(DownloadSheet.start)
    }

    func copyLinks(of ids: Set<DownloadID>) {
        copy(downloads.targets(of: .remove, in: ids).map(\.base.url).filter { !$0.isEmpty }.joined(separator: "\n"))
    }
}

/// The action that is always in reach, in the list as an icon and in the details with its name.
struct MainButton: View {
    let item: DownloadItem
    let host: any DownloadHost

    private var downloads: DownloadsModel { host.downloads }

    var body: some View {
        switch item.state {
        case .completed where item.base.isPage && host.abilities.fetchesVideos:
            button("Look for a Video", "film") { downloads.lookForVideo(item.id) }
        case .completed where item.base.unpacked != nil:
            button("Open Unpacked Folder", "folder") { host.openUnpacked(item.id) }
        case .completed, .seeding:
            #if os(macOS)
                button("Show in Finder", "magnifyingglass") { host.showFiles(of: [item.id]) }
            #else
                ShareLink(item: item.download.file)
            #endif
        case .paused:
            button("Resume", "play.fill") { downloads.perform(.resume, on: [item.id]) }
        case .cancelled:
            button(item.state.resumeLabel, "arrow.clockwise") { downloads.perform(.resume, on: [item.id]) }
        case .failed:
            let step = item.base.advice(host.abilities).steps[0]
            button(step.title, step.symbol) { host.take(step, for: item.id) }
        case .queued where item.base.startAt != nil:
            button("Start Now", "play.fill") { downloads.perform(.startNow, on: [item.id]) }
        default:
            button("Pause", "pause.fill") { downloads.perform(.pause, on: [item.id]) }
        }
    }

    private func button(_ title: String, _ symbol: String, action: @escaping @MainActor () -> Void) -> some View {
        Button(title, systemImage: symbol, action: action).help(title)
    }
}
