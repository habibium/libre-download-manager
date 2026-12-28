import LdmKit
import QuickLook
import SwiftUI

/// The iPad shows the list and a page side by side, the iPhone one after the other.
struct DownloadsScreen: View {
    @Bindable var phone: PhoneModel
    @State private var visibility = NavigationSplitViewVisibility.all
    @State private var showsSettings = false
    @Environment(\.horizontalSizeClass) private var sizeClass

    private var downloads: DownloadsModel { phone.downloads }

    var body: some View {
        NavigationSplitView(columnVisibility: $visibility, preferredCompactColumn: $phone.column) {
            DownloadsList(phone: phone, isAlone: sizeClass == .compact, showsSettings: $showsSettings)
                .navigationSplitViewColumnWidth(min: 320, ideal: 380, max: 460)
        } detail: {
            PageView(phone: phone, isAlone: sizeClass == .compact)
        }
        .navigationSplitViewStyle(.balanced)
        // Otherwise the same row could not be opened twice in a row.
        .onChange(of: phone.column) { _, column in
            if column == .sidebar, sizeClass == .compact { phone.page = nil }
        }
        .sheet(item: $phone.form) { form in
            AddScreen(form: form, folders: phone.folders, done: phone.added, reveal: downloads.reveal)
        }
        .sheet(item: $phone.linkPage) { page in
            PageScreen(form: page, done: phone.added)
        }
        .sheet(isPresented: $showsSettings) {
            SettingsScreen(phone: phone)
        }
        .sheets(of: phone, $phone.sheet)
        .quickLookPreview($phone.preview)
        .alerts(of: downloads)
        .onChange(of: downloads.offer != nil && downloads.settings != nil, initial: true) { phone.showOffer() }
        .onOpenURL { downloads.open([$0]) }
        .task { await downloads.watch() }
    }
}

private struct PageView: View {
    let phone: PhoneModel
    let isAlone: Bool

    var body: some View {
        // While the page of an iPhone moves out, there is no current one any more.
        switch phone.page ?? (isAlone ? phone.lastPage : nil) ?? .statistics {
        case .statistics:
            StatisticsView(host: phone)
                .navigationTitle("Statistics")
                .navigationBarTitleDisplayMode(.inline)
        case .download(let id):
            if let item = phone.downloads.list.items.first(where: { $0.id == id }) {
                DetailsView(item: item, host: phone)
                    .id(id)
                    .navigationTitle("Details")
                    .navigationBarTitleDisplayMode(.inline)
            } else {
                // It was removed.
                Color.clear.onAppear(perform: phone.leavePage)
            }
        }
    }
}

private struct DownloadsList: View {
    @Bindable var phone: PhoneModel
    let isAlone: Bool
    @Binding var showsSettings: Bool

    private var downloads: DownloadsModel { phone.downloads }

    var body: some View {
        ScrollViewReader { scroller in
            List(selection: $phone.page) {
                ForEach(downloads.list.visible) { item in
                    ListRow(item: item, phone: phone)
                        .tag(PhoneModel.Page.download(item.id))
                        .selectionDisabled(phone.chosen != nil)
                }
            }
            .listStyle(.plain)
            .onChange(of: downloads.revealed, initial: true) { _, id in
                guard let id else { return }
                scroller.scrollTo(id)
                if !isAlone { phone.page = .download(id) }
                downloads.hasRevealed()
            }
        }
        .overlay {
            ListPlaceholder(
                downloads: downloads,
                hint: "Add a link or a torrent file here, or share one from another app", connect: phone.connect
            ) {}
        }
        .offersUndo(of: downloads)
        .topBar {
            VStack(spacing: 0) {
                if phone.clipboard.finding != nil {
                    ClipboardNotice(offers: phone.clipboard, downloads: downloads)
                    Divider()
                }
                ListHeader(host: phone, connect: phone.connect) { phone.show(.statistics) }
            }
        }
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
        .searchable(text: Bindable(downloads.list).search, prompt: "Search")
        .toolbar {
            if phone.chosen == nil {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Settings", systemImage: "gearshape") { showsSettings = true }
                }
                ToolbarItem(placement: .topBarTrailing) { ListMenu(phone: phone) }
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Add Download", systemImage: "plus") { downloads.open() }
                        .disabled(downloads.connection != .connected)
                }
            } else {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { phone.chosen = nil }
                }
                ToolbarItemGroup(placement: .bottomBar) { ChosenActions(phone: phone) }
            }
        }
        .dropDestination(for: OfferedItem.self) { items, _ in
            downloads.open(items, otherwise: "Only links, magnet links and torrent files can be added")
        }
    }

    private var title: String {
        guard let chosen = phone.chosen else { return "Downloads" }
        return chosen.isEmpty ? "Select Downloads" : "\(chosen.count) Selected"
    }
}

/// Nothing in here depends on the downloads: a menu that is made anew while it is open takes no taps.
private struct ListMenu: View {
    let phone: PhoneModel

    var body: some View {
        Menu("More", systemImage: "ellipsis") {
            Button("Statistics", systemImage: "chart.bar.xaxis") { phone.show(.statistics) }
            Button("Select", systemImage: "checkmark.circle") { phone.chosen = [] }
            Button("Links on a Page…", systemImage: "list.bullet.rectangle", action: phone.openPageLinks)
            Divider()
            PlanItems(downloads: phone.downloads)
            Divider()
            Button("Pause All", systemImage: "pause", action: phone.downloads.pauseAll)
            Button("Resume All", systemImage: "play", action: phone.downloads.resumeAll)
            Button("Clear Finished", systemImage: "checklist", action: phone.downloads.clearFinished)
        }
    }
}

private struct ListRow: View {
    let item: DownloadItem
    let phone: PhoneModel

    var body: some View {
        if let chosen = phone.chosen {
            Button {
                phone.toggleChosen(item.id)
            } label: {
                DownloadRow(item: item, host: phone, isChosen: chosen.contains(item.id))
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(chosen.contains(item.id) ? .isSelected : [])
        } else {
            DownloadRow(item: item, host: phone)
                .swipeActions(edge: .trailing) {
                    Button("Remove", systemImage: "trash", role: .destructive) { perform(.remove) }
                }
                .swipeActions(edge: .leading) {
                    if item.state.canPause {
                        Button(item.state.pauseLabel, systemImage: "pause.fill") { perform(.pause) }
                    } else if item.state.canResume {
                        Button(item.state.resumeLabel, systemImage: "play.fill") { perform(.resume) }
                            .tint(.accentColor)
                    }
                }
                .contextMenu { DownloadMenu(host: phone, ids: [item.id]) }
        }
    }

    private func perform(_ action: DownloadAction) {
        phone.downloads.perform(action, on: [item.id])
    }
}

/// What can be done with several downloads at once.
private struct ChosenActions: View {
    let phone: PhoneModel

    private var ids: Set<DownloadID> { phone.chosen ?? [] }

    var body: some View {
        let downloads = phone.downloads
        Button("Pause", systemImage: "pause") { downloads.perform(.pause, on: ids) }
            .disabled(downloads.targets(of: .pause, in: ids).isEmpty)
        Spacer()
        Button("Resume", systemImage: "play") { downloads.perform(.resume, on: ids) }
            .disabled(downloads.targets(of: .resume, in: ids).isEmpty)
        Spacer()
        Menu("Priority", systemImage: "chevron.up.chevron.down") { PriorityItems(downloads: downloads, ids: ids) }
            .disabled(downloads.targets(of: .limitSpeed, in: ids).isEmpty)
        Spacer()
        Button("Remove", systemImage: "trash") {
            downloads.perform(.remove, on: ids)
            phone.chosen = nil
        }
        .disabled(ids.isEmpty)
    }
}
