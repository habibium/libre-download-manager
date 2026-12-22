import LdmKit
import QuickLook
import SwiftUI

struct DownloadListView: View {
    @Bindable var app: AppModel

    private var downloads: DownloadsModel { app.downloads }

    var body: some View {
        ScrollViewReader { scroller in
            List(downloads.list.visible, selection: $app.selection) { item in
                DownloadRow(item: item, app: app)
            }
            .contextMenu(forSelectionType: DownloadID.self) { ids in
                DownloadMenu(app: app, ids: ids)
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
        .overlay { ListPlaceholder(app: app) }
        .accessibilityIdentifier("downloads")
    }
}

/// Shown instead of an empty list.
private struct ListPlaceholder: View {
    let app: AppModel
    /// Starting the engine usually takes less, and then a spinner would only flash.
    @State private var isSlow = false

    var body: some View {
        let list = app.downloads.list
        if !list.isEmpty {
            if list.visible.isEmpty {
                if list.search.isEmpty {
                    ContentUnavailableView(list.filter.nothingFound, systemImage: "arrow.down.circle")
                } else {
                    ContentUnavailableView.search(text: list.search)
                }
            }
        } else {
            switch app.downloads.connection {
            case .starting:
                ProgressView("Starting…")
                    .opacity(isSlow ? 1 : 0)
                    .task {
                        try? await Task.sleep(for: .milliseconds(500))
                        isSlow = true
                    }
            case .lost(let title, let details, let action):
                ContentUnavailableView {
                    Label(title, systemImage: "exclamationmark.triangle")
                } description: {
                    Text(details)
                } actions: {
                    Button(action, action: app.engine.retryNow)
                }
            case .connected:
                ContentUnavailableView {
                    Label("No Downloads", systemImage: "arrow.down.circle")
                } description: {
                    Text("Paste a link or drop it here")
                } actions: {
                    Button("Add Download…") { app.downloads.offer([]) }
                    SettingsLink { Text("Set Up Browsers…") }
                        .buttonStyle(.link)
                }
            }
        }
    }
}
