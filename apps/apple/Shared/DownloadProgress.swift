import LdmKit
import SwiftUI

/// The part of a row that changes all the time. Only this view reads `item.download`, so progress
/// redraws nothing else.
struct DownloadProgress: View {
    let item: DownloadItem
    var note: (Download) -> LocalizedStringKey? = { _ in nil }

    var body: some View {
        let download = item.download
        VStack(alignment: .leading, spacing: 4) {
            // No bar for an unknown length: an endless one says less than the size below it.
            if let fraction = download.fraction, !download.state.isFinished {
                ProgressView(value: fraction)
                    .progressViewStyle(.linear)
                    .tint(download.state.isActive ? nil : .secondary)
            }
            HStack(alignment: .firstTextBaseline, spacing: 4) {
                if download.state == .failed {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .symbolRenderingMode(.multicolor)
                }
                Text(download.text.summary)
                    .monospacedDigit()
                    .lineLimit(3)
            }
            .font(.callout)
            .foregroundStyle(.secondary)
            if let note = note(download) {
                Text(note)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        }
    }
}
