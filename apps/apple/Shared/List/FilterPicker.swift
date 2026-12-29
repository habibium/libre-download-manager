import LdmKit
import SwiftUI

struct FilterPicker: View {
    @Bindable var list: DownloadList
    /// All that there are, in the order of the settings.
    let categories: [FileCategory]
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        // Segments do not grow with the text size.
        if typeSize.isAccessibilitySize {
            VStack(alignment: .leading) {
                states.pickerStyle(.menu)
                CategoryPicker(list: list, categories: categories)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        } else {
            HStack(spacing: 10) {
                states.pickerStyle(.segmented).labelsHidden()
                CategoryPicker(list: list, categories: categories)
            }
        }
    }

    private var states: some View {
        Picker("Show", selection: $list.filter) {
            ForEach(DownloadFilter.allCases, id: \.self) { filter in
                Text(filter.title).tag(filter)
            }
        }
    }
}

/// Only those that have downloads. With a single one there is nothing to choose.
private struct CategoryPicker: View {
    @Bindable var list: DownloadList
    let categories: [FileCategory]

    var body: some View {
        let shown = categories.filter { list.categories.contains($0.id) }
        if shown.count > 1 || list.category != nil {
            let current = shown.first { $0.id == list.category }
            Menu {
                Picker("Category", selection: $list.category) {
                    Text("All Categories").tag(String?.none)
                    ForEach(shown) { Label($0.name, systemImage: $0.symbol).tag(Optional($0.id)) }
                }
                .pickerStyle(.inline)
                .labelsHidden()
            } label: {
                Label(current?.name ?? "Category", systemImage: current?.symbol ?? "line.3.horizontal.decrease")
                    .labelStyle(.titleAndIcon)
            }
            #if os(iOS)
                .buttonStyle(.bordered)
                .controlSize(.small)
            #endif
            .fixedSize()
            .accessibilityLabel("Category: \(current?.name ?? "all")")
            .help("Show only one kind of file")
        }
    }
}

extension DownloadFilter {
    var title: String {
        switch self {
        case .all: "All"
        case .active: "Active"
        case .finished: "Finished"
        }
    }

    fileprivate var nothingFound: (title: String, hint: String) {
        switch self {
        case .all: ("No Downloads", "")
        case .active: ("Nothing Is Running", "Add a link, or resume a paused download")
        case .finished: ("Nothing Finished Yet", "Finished and failed downloads are listed here until you clear them")
        }
    }
}

/// Shown instead of an empty list. Says how to begin, or why there is nothing.
struct ListPlaceholder<Actions: View>: View {
    let downloads: DownloadsModel
    /// How links get here on this system.
    let hint: String
    let connect: @MainActor () -> Void
    @ViewBuilder let actions: Actions
    /// Starting the engine usually takes less, and then a spinner would only flash.
    @State private var isSlow = false

    var body: some View {
        let list = downloads.list
        if !list.visible.isEmpty {
            EmptyView()
        } else if !list.search.isEmpty {
            ContentUnavailableView.search(text: list.search)
        } else if !list.isEmpty {
            let ofCategory = (title: "Nothing of This Kind", hint: "Choose another category, or show all of them")
            let nothing = list.category == nil ? list.filter.nothingFound : ofCategory
            ContentUnavailableView(
                nothing.title, systemImage: "arrow.down.circle", description: Text(nothing.hint))
        } else {
            switch downloads.connection {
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
                    Button(action, action: connect).buttonStyle(.borderedProminent)
                }
            case .connected:
                ContentUnavailableView {
                    Label("No Downloads", systemImage: "arrow.down.circle")
                } description: {
                    Text(hint)
                } actions: {
                    Button("Add Download") { downloads.open() }.buttonStyle(.borderedProminent)
                    actions
                }
            }
        }
    }
}
