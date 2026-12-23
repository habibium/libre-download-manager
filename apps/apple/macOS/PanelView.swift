import LdmKit
import SwiftUI

/// Beside the list: what is selected, or everything together.
struct PanelView: View {
    let app: AppModel

    var body: some View {
        if app.panel == .statistics {
            StatisticsView(host: app)
        } else {
            // Not from the index, which would not notice that one is removed.
            let selected = app.downloads.list.items.filter { app.selection.contains($0.id) }
            if selected.count == 1 {
                DetailsView(item: selected[0], host: app).id(selected[0].id)
            } else if selected.isEmpty {
                ContentUnavailableView(
                    "No Download Selected", systemImage: "info.circle",
                    description: Text("Select one to see its speed, parts and sources"))
            } else {
                SeveralDownloads(app: app, items: selected)
            }
        }
    }
}

private struct SeveralDownloads: View {
    let app: AppModel
    let items: [DownloadItem]

    var body: some View {
        let ids = Set(items.map(\.id))
        ContentUnavailableView {
            Label("\(items.count) Downloads Selected", systemImage: "square.stack")
        } description: {
            Text("\(items.count { $0.state.isActive }) running, \(items.count { $0.state.hasFile }) complete")
        } actions: {
            HStack {
                Button("Pause", systemImage: "pause.fill") { app.downloads.perform(.pause, on: ids) }
                    .disabled(app.downloads.targets(of: .pause, in: ids).isEmpty)
                Button("Resume", systemImage: "play.fill") { app.downloads.perform(.resume, on: ids) }
                    .disabled(app.downloads.targets(of: .resume, in: ids).isEmpty)
                Menu("More") { DownloadMenu(host: app, ids: ids) }.fixedSize()
            }
        }
    }
}
