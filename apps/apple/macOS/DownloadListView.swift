import LdmKit
import QuickLook
import SwiftUI

struct DownloadListView: View {
    @Bindable var app: AppModel

    private var downloads: DownloadsModel { app.downloads }

    var body: some View {
        ScrollViewReader { scroller in
            List(downloads.list.visible, selection: $app.selection) { item in
                DownloadRow(item: item, host: app)
            }
            .contextMenu(forSelectionType: DownloadID.self) { ids in
                if !ids.isEmpty { DownloadMenu(host: app, ids: ids) }
            } primaryAction: { ids in
                app.activate(ids)
            }
            .onDeleteCommand { downloads.perform(.remove, on: app.selection) }
            .onKeyPress(.space) { app.togglePreview() ? .handled : .ignored }
            .quickLookPreview($app.preview)
            .onChange(of: downloads.revealed, initial: true) { _, id in
                guard let id else { return }
                app.selection = [id]
                scroller.scrollTo(id)
                downloads.hasRevealed()
            }
        }
        .overlay {
            ListPlaceholder(
                downloads: downloads,
                hint: "Copy a link and press ⌘V here, or drop links and torrent files onto the window",
                connect: app.engine.retryNow
            ) {
                Button("Set Up Browsers…", action: setUpBrowsers).buttonStyle(.link)
            }
        }
        .accessibilityIdentifier("downloads")
        .offersUndo(of: downloads)
        .topBar {
            ListHeader(host: app, connect: app.engine.retryNow) { app.panel = .statistics }
        }
        .bottomBar {
            if app.clipboard.finding != nil {
                ClipboardNotice(offers: app.clipboard, downloads: downloads)
            } else if app.browserHint.isNeeded, !downloads.list.isEmpty {
                Notice(
                    text: "Take over downloads from your browser", symbol: "globe",
                    dismiss: app.browserHint.dismiss
                ) {
                    Button("Show How", action: setUpBrowsers)
                }
            }
        }
        .onChange(of: downloads.list.isEmpty) { _, isEmpty in
            if !isEmpty, app.selection.isEmpty, let newest = downloads.list.visible.first {
                app.selection = [newest.id]
            }
        }
    }

    private func setUpBrowsers() {
        app.openSettings(.browsers)
    }
}
