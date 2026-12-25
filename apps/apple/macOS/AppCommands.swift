import LdmKit
import SwiftUI

struct AppCommands: Commands {
    let app: AppModel

    var body: some Commands {
        CommandGroup(replacing: .newItem) { FileItems(downloads: app.downloads, app: app) }
        CommandGroup(before: .toolbar) {
            FilterItems(downloads: app.downloads, list: app.downloads.list)
            PanelItems(app: app)
        }
        CommandMenu("Downloads") {
            SelectionItems(app: app)
            Divider()
            ListItems(downloads: app.downloads)
        }
        CommandGroup(before: .appTermination) {
            Button("Quit and Stop Downloads", action: app.quitAndStop)
        }
        CommandGroup(replacing: .help) {
            Link("Libre Download Manager Help", destination: AppLinks.help)
        }
    }
}

enum AppLinks {
    static let help = URL(string: "https://github.com/habibium/libre-download-manager#readme")!
    static let firefox = URL(string: "https://github.com/habibium/libre-download-manager#firefox")!
}

// Views of their own, because only those are sure to follow the model.

private struct FileItems: View {
    let downloads: DownloadsModel
    let app: AppModel

    var body: some View {
        Button("Add Download…") { downloads.open() }
            .keyboardShortcut("n")
            .disabled(downloads.connection != .connected)
        Button("Add Links From Clipboard", action: app.addFromClipboard)
            .keyboardShortcut("v", modifiers: [.command, .shift])
            .disabled(downloads.connection != .connected)
        Button("Links on a Page…", action: app.openPageLinks)
            .keyboardShortcut("l")
            .disabled(downloads.connection != .connected)
    }
}

private struct FilterItems: View {
    let downloads: DownloadsModel
    @Bindable var list: DownloadList

    var body: some View {
        ForEach(Array(zip(DownloadFilter.allCases, "123")), id: \.0) { filter, key in
            Toggle(filter.title, isOn: $list[isFilteredBy: filter])
                .keyboardShortcut(KeyEquivalent(key))
        }
        .disabled(list.isEmpty)
        Menu("Category") {
            Toggle("All Categories", isOn: $list[isInCategory: nil])
            Divider()
            ForEach((downloads.settings?.categories ?? []).filter { list.categories.contains($0.id) }) { category in
                Toggle(category.name, systemImage: category.symbol, isOn: $list[isInCategory: category.id])
            }
        }
        .disabled(list.categories.isEmpty)
        Divider()
    }
}

private struct PanelItems: View {
    @Bindable var app: AppModel

    var body: some View {
        Toggle("Details", isOn: $app.showsDetails).keyboardShortcut("i")
        Toggle("Statistics", isOn: $app.showsStatistics).keyboardShortcut("i", modifiers: [.command, .shift])
        Divider()
    }
}

private struct SelectionItems: View {
    let app: AppModel

    var body: some View {
        DownloadMenu(host: app, ids: app.selection, isInMenuBar: true)
    }
}

private struct ListItems: View {
    let downloads: DownloadsModel

    var body: some View {
        Button("Pause All", action: downloads.pauseAll)
            .keyboardShortcut(".", modifiers: [.command, .option])
            .disabled(!downloads.list.canPauseAny)
        Button("Resume All", action: downloads.resumeAll)
            .keyboardShortcut("/", modifiers: [.command, .option])
            .disabled(!downloads.list.canResumeAny)
        Button("Clear Finished", action: downloads.clearFinished)
            .disabled(!downloads.list.canClear)
        Divider()
        PlanItems(downloads: downloads).disabled(downloads.connection != .connected)
    }
}
