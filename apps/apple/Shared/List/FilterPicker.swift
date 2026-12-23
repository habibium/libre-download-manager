import LdmKit
import SwiftUI

struct FilterPicker: View {
    @Bindable var list: DownloadList
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let picker = Picker("Show", selection: $list.filter) {
            ForEach(DownloadFilter.allCases, id: \.self) { filter in
                Text(filter.title).tag(filter)
            }
        }
        // Segments do not grow with the text size.
        if typeSize.isAccessibilitySize {
            picker.pickerStyle(.menu)
        } else {
            picker.pickerStyle(.segmented).labelsHidden()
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
            let nothing = list.filter.nothingFound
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
