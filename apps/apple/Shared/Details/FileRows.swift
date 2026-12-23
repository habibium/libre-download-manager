import LdmKit
import SwiftUI

/// The files of a torrent as a tree with check marks.
struct FileRows: View {
    /// Thousands of rows at once would keep the app busy.
    private static let portion = 200

    let tree: FileTree
    var showsProgress = false
    let toggle: @MainActor (Int) -> Void
    let toggleOpen: @MainActor (Int) -> Void
    @State private var limit = Self.portion

    var body: some View {
        let rows = tree.rows
        ForEach(rows.prefix(limit)) { row in
            FileRow(row: row, showsProgress: showsProgress, toggle: toggle, toggleOpen: toggleOpen)
        }
        if rows.count > limit {
            Button("Show More") { limit += Self.portion }
        }
    }
}

private struct FileRow: View {
    let row: FileTree.Row
    let showsProgress: Bool
    let toggle: @MainActor (Int) -> Void
    let toggleOpen: @MainActor (Int) -> Void

    private var size: String {
        let size = Format.size(row.node.size)
        return showsProgress && row.node.choice != .nothing && row.node.fraction < 1
            ? "\(Format.percent(row.node.fraction)) of \(size)" : size
    }

    var body: some View {
        HStack(spacing: 8) {
            Button(row.isOpen ? "Close" : "Open", systemImage: row.isOpen ? "chevron.down" : "chevron.forward") {
                toggleOpen(row.id)
            }
            .labelStyle(.iconOnly)
            .font(.caption.weight(.semibold))
            .frame(width: 14)
            .opacity(row.node.isFolder ? 1 : 0)
            .disabled(!row.node.isFolder)
            .accessibilityHidden(!row.node.isFolder)
            Button {
                toggle(row.id)
            } label: {
                content
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(row.node.name), \(size)")
            .accessibilityValue(state)
            .accessibilityAddTraits(.isToggle)
        }
        .buttonStyle(.plain)
        .padding(.leading, Double(min(row.depth, 8)) * 18)
    }

    private var content: some View {
        HStack(spacing: 8) {
            Image(systemName: symbol)
                .foregroundStyle(row.node.choice == .nothing ? Color.secondary : Theme.received)
            Image(systemName: FileSymbol.name(for: row.node.name, isFolder: row.node.isFolder))
                .foregroundStyle(.secondary)
                .frame(width: 20)
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Text(row.node.name).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 8)
                    Text(size).font(.caption).monospacedDigit().foregroundStyle(.secondary).fixedSize()
                }
                if showsProgress, row.node.choice != .nothing, row.node.fraction < 1 {
                    ProgressView(value: row.node.fraction).progressViewStyle(.linear)
                }
            }
        }
        .contentShape(.rect)
    }

    private var symbol: String {
        switch row.node.choice {
        case .nothing: "square"
        case .some: "minus.square.fill"
        case .everything: "checkmark.square.fill"
        }
    }

    private var state: LocalizedStringKey {
        switch row.node.choice {
        case .nothing: "Not selected"
        case .some: "Partly selected"
        case .everything: "Selected"
        }
    }
}
