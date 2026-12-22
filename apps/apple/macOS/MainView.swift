import LdmKit
import SwiftUI

struct MainView: View {
    @Bindable var app: AppModel
    @State private var form: AddForm?

    private var downloads: DownloadsModel { app.downloads }

    var body: some View {
        DownloadListView(app: app)
            .safeAreaInset(edge: .top, spacing: 0) {
                if case .lost(_, let details, let action) = downloads.connection, !downloads.list.isEmpty {
                    ConnectionBar(details: details, action: action, connect: app.engine.retryNow)
                }
            }
            .toolbar {
                ToolbarItem(placement: .principal) {
                    FilterPicker(list: downloads.list)
                }
                ToolbarItem(placement: .primaryAction) {
                    Button("Add Download", systemImage: "plus") { downloads.offer([]) }
                        .help("Add a download")
                        .disabled(downloads.connection != .connected)
                }
            }
            .searchable(text: Bindable(downloads.list).search, prompt: "Search")
            .dropDestination(for: LinkText.self) { items, _ in
                form == nil && downloads.offerLinks(in: items.joined, otherwise: "This is not a web link")
            }
            .pasteDestination(for: LinkText.self) { items in
                downloads.offerLinks(in: items.joined, otherwise: "There is no web link in the clipboard")
            }
            .sheet(item: $form) { form in
                AddView(form: form) { newest in
                    if let newest { downloads.reveal(newest) }
                    Task { await Notifications.askForPermission() }
                }
            }
            .sheet(item: $app.limited) { form in
                SpeedLimitView(form: form, apply: downloads.setSpeedLimit)
                    .frame(width: 360)
            }
            .alerts(of: downloads)
            .onChange(of: canShowOffer, initial: true) { showOffer() }
            .frame(minWidth: 460, minHeight: 280)
    }

    /// Links can arrive before the engine has answered.
    private var canShowOffer: Bool {
        downloads.offeredLinks != nil && downloads.settings != nil && downloads.connection == .connected
    }

    private func showOffer() {
        guard canShowOffer, let settings = downloads.settings, let links = downloads.takeOfferedLinks() else { return }
        if let form {
            form.add(links)
        } else {
            form = AddForm(
                engine: downloads.engine, settings: settings, links: links.isEmpty ? AppModel.suggestedLinks : links)
        }
    }
}

private struct FilterPicker: View {
    @Bindable var list: DownloadList

    var body: some View {
        Picker("Show", selection: $list.filter) {
            ForEach(DownloadFilter.allCases, id: \.self) { filter in
                Text(filter.title).tag(filter)
            }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .disabled(list.isEmpty)
    }
}

/// Above a list that may be out of date.
private struct ConnectionBar: View {
    let details: String
    let action: String
    let connect: @MainActor () -> Void

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Label(details, systemImage: "exclamationmark.triangle")
                Spacer()
                Button(action, action: connect)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
            Divider()
        }
        .background(.bar)
    }
}
