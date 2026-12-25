import LdmKit
import SwiftUI

/// The part of a row that changes all the time. Only this view reads `item.download`, so progress
/// redraws nothing else.
struct ProgressLines: View {
    let item: DownloadItem
    var note: @MainActor (Download) -> String? = { _ in nil }

    var body: some View {
        let download = item.download
        VStack(alignment: .leading, spacing: 4) {
            // No bar for an unknown length: an endless one says less than the size below it.
            if let progress = download.progress {
                ProgressView(value: progress)
                    .progressViewStyle(.linear)
                    .tint(download.state.isActive ? Theme.received : .gray)
            }
            if let request = download.request {
                Label(request, systemImage: "cursorarrow.click").lineLimit(3)
            } else if download.state == .failed {
                Label(Advice.plain(download.text.summary), systemImage: "exclamationmark.triangle.fill")
                    .symbolRenderingMode(.multicolor)
                    .lineLimit(3)
            } else {
                Text(download.text.summary).monospacedDigit().lineLimit(3)
            }
            if let note = note(download) {
                Text(note).font(.footnote)
            }
        }
        .font(.callout)
        .foregroundStyle(.secondary)
    }
}

/// Symbols behind the name, for what is not usual.
struct Marks: View {
    let item: DownloadItem

    var body: some View {
        if !item.state.hasFile, !item.state.isFinished {
            switch item.priority {
            case .high: mark("chevron.up.2", "High priority")
            case .low: mark("chevron.down.2", "Low priority")
            case .normal: EmptyView()
            }
        }
        if item.isVerified { mark("checkmark.seal", "Verified") }
        if item.state == .queued, item.base.startAt != nil { mark("clock", "Starts later") }
        if item.state == .completed {
            if item.base.unpacked != nil { mark("shippingbox", "Unpacked") }
            if item.base.isPage { mark("globe", "A web page, not a file") }
        }
    }

    private func mark(_ symbol: String, _ title: LocalizedStringKey) -> some View {
        Image(systemName: symbol)
            .font(.caption.weight(.semibold))
            .foregroundStyle(.secondary)
            .accessibilityLabel(title)
            .help(title)
    }
}
