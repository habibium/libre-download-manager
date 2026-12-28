import LdmKit
import SwiftUI

struct MainView: View {
    @Bindable var app: AppModel
    @State private var form: AddForm?
    @Environment(\.openSettings) private var openSettings
    @Environment(\.controlActiveState) private var activeState

    private var downloads: DownloadsModel { app.downloads }

    var body: some View {
        DownloadListView(app: app)
            .folderPicker(isPresented: $app.isChoosingFolder, current: downloads.settings?.downloadDirectory ?? "") {
                app.move(to: $0)
            }
            .searchable(text: Bindable(downloads.list).search, prompt: "Search")
            .toolbar {
                ToolbarItem(placement: .primaryAction) {
                    Button("Add Download", systemImage: "plus") { downloads.open() }
                        .help("Add a download")
                        .disabled(downloads.connection != .connected)
                }
                ToolbarItemGroup(placement: .primaryAction) {
                    Toggle("Statistics", systemImage: "chart.bar.xaxis", isOn: $app.showsStatistics)
                        .help("Show statistics")
                    Toggle("Details", systemImage: "sidebar.trailing", isOn: $app.showsDetails)
                        .help("Show details of the selected download")
                }
            }
            .frame(minWidth: 380, minHeight: 320)
            .inspector(isPresented: $app.showsPanel) {
                PanelView(app: app).inspectorColumnWidth(min: 330, ideal: 420, max: 640)
            }
            .navigationTitle("Downloads")
            .dropDestination(for: OfferedItem.self) { items, _ in
                downloads.open(items, otherwise: "Only links, magnet links and torrent files can be added")
            }
            .pasteDestination(for: OfferedItem.self) { items in
                downloads.open(items, otherwise: "There is no link in the clipboard")
            }
            .onOpenURL { downloads.open([$0]) }
            .sheet(item: $form) { form in
                AddView(form: form, done: added, reveal: downloads.reveal)
            }
            .sheet(item: $app.page) { page in
                PageView(form: page, done: added)
            }
            .sheets(of: app, $app.sheet)
            .alerts(of: downloads)
            .onChange(of: canShowOffer, initial: true) { showOffer() }
            .onChange(of: canOfferClipboard, initial: true) { if canOfferClipboard { app.windowGotFocus() } }
            .onAppear { app.showSettings = { openSettings() } }
            .task { await downloads.watch() }
            .followsAppearanceOfTests()
    }

    private func added(_ added: [DownloadID]) {
        added.forEach(downloads.added)
        if let newest = added.last { downloads.reveal(newest) }
        Task { await Notifications.askForPermission() }
    }

    private var canOfferClipboard: Bool {
        activeState == .key && downloads.connection == .connected && form == nil && app.page == nil
    }

    /// Links can arrive before the engine has answered.
    private var canShowOffer: Bool {
        downloads.offer != nil && downloads.settings != nil && downloads.connection == .connected
    }

    private func showOffer() {
        guard canShowOffer, let settings = downloads.settings, let offer = downloads.takeOffer() else { return }
        app.clipboard.dismiss()
        if let form {
            form.add(offer)
        } else {
            form = AddForm(
                engine: downloads.engine, settings: settings,
                offer: offer.isEmpty ? Offer(links: AppModel.suggestedLinks) : offer)
        }
    }
}
