import LdmKit
import SwiftUI

/// One download in the list. Only `ProgressLines` is drawn again while it runs.
struct DownloadRow: View {
    let item: DownloadItem
    let host: any DownloadHost
    /// Set while several are being chosen by hand.
    var isChosen: Bool?
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        HStack(spacing: 12) {
            if let isChosen {
                Image(systemName: isChosen ? "checkmark.circle.fill" : "circle")
                    .font(.title3)
                    .foregroundStyle(isChosen ? Color.accentColor : .secondary)
                    .accessibilityHidden(true)
            }
            HStack(spacing: 12) {
                if !typeSize.isAccessibilitySize { FileIcon(item: item, size: 32) }
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        name
                        Marks(item: item)
                    }
                    ProgressLines(item: item, note: { host.note(on: $0) })
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .contentShape(.rect)
            .accessibilityElement(children: .combine)
            if isChosen == nil {
                MainButton(item: item, host: host)
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    #if os(iOS)
                        .frame(minWidth: 44, minHeight: 44)
                    #endif
            }
        }
        #if os(macOS)
            .padding(.vertical, 6)
        #endif
    }

    private var name: some View {
        Text(item.filename)
            .truncationMode(.middle)
            #if os(macOS)
                .lineLimit(1)
                .help(item.filename)
            #else
                .lineLimit(typeSize.isAccessibilitySize ? 4 : 2)
            #endif
    }
}
