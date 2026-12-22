import LdmKit
import QuickLook
import SwiftUI

/// On the iPad the filters stay beside the list, on the iPhone they are one step back.
struct DownloadsScreen: View {
    @Bindable var phone: PhoneModel
    @State private var filter: DownloadFilter? = .all
    @State private var column = NavigationSplitViewColumn.detail
    @State private var showsSettings = false

    private var downloads: DownloadsModel { phone.downloads }

    var body: some View {
        NavigationSplitView(preferredCompactColumn: $column) {
            List(selection: $filter) {
                ForEach(DownloadFilter.allCases, id: \.self) { filter in
                    Label(filter.title, systemImage: filter.symbol).tag(filter)
                }
            }
            .navigationTitle("Downloads")
        } detail: {
            NavigationStack {
                DownloadsList(phone: phone, showsSettings: $showsSettings)
            }
        }
        .onChange(of: filter) { _, filter in
            if let filter { downloads.list.filter = filter }
        }
        .onChange(of: downloads.list.filter) { _, current in
            if filter != nil { filter = current }
        }
        .sheet(item: $phone.form) { form in
            AddScreen(form: form, folders: phone.folders, done: phone.added)
        }
        .sheet(isPresented: $showsSettings) {
            SettingsScreen(phone: phone)
        }
        .alerts(of: downloads)
        .onChange(of: downloads.offeredLinks != nil && downloads.settings != nil, initial: true) { phone.showOffer() }
    }
}

private struct DownloadsList: View {
    let phone: PhoneModel
    @Binding var showsSettings: Bool
    @State private var preview: URL?
    @State private var limited: SpeedLimitForm?

    private var downloads: DownloadsModel { phone.downloads }

    var body: some View {
        ScrollViewReader { scroller in
            List(downloads.list.visible) { item in
                PhoneRow(item: item, downloads: downloads, isOnline: phone.isOnline, open: open, limit: limit)
            }
            .listStyle(.plain)
            .onChange(of: downloads.revealed, initial: true) { _, id in
                guard let id else { return }
                scroller.scrollTo(id)
                downloads.hasRevealed()
            }
        }
        .overlay { PhonePlaceholder(phone: phone) }
        .navigationTitle(downloads.list.filter.title)
        .navigationBarTitleDisplayMode(.inline)
        .searchable(text: Bindable(downloads.list).search, prompt: "Search")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                ListMenu(downloads: downloads, showsSettings: $showsSettings)
            }
            ToolbarItem(placement: .primaryAction) {
                Button("Add Download", systemImage: "plus") { downloads.offer([]) }
                    .keyboardShortcut("n")
                    .disabled(downloads.connection != .connected)
            }
        }
        .dropDestination(for: LinkText.self) { items, _ in
            downloads.offerLinks(in: items.joined, otherwise: "This is not a web link")
        }
        .quickLookPreview($preview)
        .sheet(item: $limited) { form in
            NavigationStack {
                SpeedLimitView(form: form, apply: downloads.setSpeedLimit)
                    .navigationBarTitleDisplayMode(.inline)
            }
            .presentationDetents([.medium])
        }
    }

    private func open(_ download: Download) {
        if FileManager.default.fileExists(atPath: download.file.path) {
            preview = download.file
        } else {
            downloads.notice = "“\(download.filename)” has been moved or deleted"
        }
    }

    private func limit(_ download: Download) {
        limited = SpeedLimitForm(ids: [download.id], title: download.filename, limit: download.speedLimit)
    }
}

private struct ListMenu: View {
    let downloads: DownloadsModel
    @Binding var showsSettings: Bool

    var body: some View {
        Menu("More", systemImage: "ellipsis") {
            Button("Pause All", systemImage: "pause", action: downloads.pauseAll)
                .disabled(!downloads.list.canPauseAny)
            Button("Resume All", systemImage: "play", action: downloads.resumeAll)
                .disabled(!downloads.list.canResumeAny)
            Button("Clear Finished", systemImage: "checklist", action: downloads.clearFinished)
                .disabled(!downloads.list.canClear)
            Divider()
            Button("Settings", systemImage: "gearshape") { showsSettings = true }
        }
    }
}

/// Shown instead of an empty list.
private struct PhonePlaceholder: View {
    let phone: PhoneModel

    var body: some View {
        let list = phone.downloads.list
        if !list.visible.isEmpty {
            EmptyView()
        } else if case .lost(let title, let details, let action) = phone.downloads.connection {
            ContentUnavailableView {
                Label(title, systemImage: "exclamationmark.triangle")
            } description: {
                Text(details)
            } actions: {
                Button(action, action: phone.connect)
            }
        } else if !list.search.isEmpty {
            ContentUnavailableView.search(text: list.search)
        } else if !list.isEmpty {
            ContentUnavailableView(list.filter.nothingFound, systemImage: "arrow.down.circle")
        } else if phone.downloads.connection == .connected {
            ContentUnavailableView {
                Label("No Downloads", systemImage: "arrow.down.circle")
            } description: {
                Text("Add a link here, or share one from another app")
            } actions: {
                Button("Add Download") { phone.downloads.offer([]) }
                    .buttonStyle(.borderedProminent)
            }
        }
    }
}

extension DownloadFilter {
    fileprivate var symbol: String {
        switch self {
        case .all: "tray.full"
        case .active: "arrow.down.circle"
        case .finished: "checkmark.circle"
        }
    }
}
