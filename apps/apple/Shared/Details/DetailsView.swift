import LdmKit
import SwiftUI

/// Everything about one download. Sections without content are left out.
struct DetailsView: View {
    let item: DownloadItem
    let host: any DownloadHost
    @State private var details: DetailsModel

    init(item: DownloadItem, host: any DownloadHost) {
        self.item = item
        self.host = host
        _details = State(initialValue: DetailsModel(downloads: host.downloads))
    }

    var body: some View {
        Form {
            Section { Hero(item: item, host: host) }
            SpeedSection(item: item, details: details)
            PartsSection(details: details)
            SourcesSection(details: details)
            FilesSection(details: details)
            PeersSection(details: details)
            AboutSection(item: item, details: details, host: host)
        }
        .formStyle(.grouped)
        .plainHeaders()
        .task(id: item.id) { await details.follow(item.id) }
        .accessibilityIdentifier("details")
    }
}

/// What it is, how far it is, and what can be done now.
private struct Hero: View {
    let item: DownloadItem
    let host: any DownloadHost
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 12) {
                if !typeSize.isAccessibilitySize { FileIcon(item: item, size: 40) }
                VStack(alignment: .leading, spacing: 2) {
                    Text(item.filename)
                        .font(.title3.weight(.semibold))
                        .lineLimit(4)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                        .accessibilityAddTraits(.isHeader)
                    StatusLine(item: item)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            if item.state == .failed {
                FailureCard(item: item, host: host)
            } else if item.state == .completed, item.base.isPage {
                PageCard(item: item, host: host)
            } else {
                HeroProgress(item: item, note: { host.note(on: $0) })
                HeroButtons(item: item, host: host)
            }
        }
        .padding(.vertical, 4)
    }
}

private struct StatusLine: View {
    let item: DownloadItem

    var body: some View {
        Text(item.download.statusLine).font(.callout).foregroundStyle(.secondary)
    }
}

private struct HeroProgress: View {
    let item: DownloadItem
    let note: @MainActor (Download) -> String?

    var body: some View {
        let download = item.download
        VStack(alignment: .leading, spacing: 6) {
            if let progress = download.progress {
                ProgressView(value: progress)
                    .progressViewStyle(.linear)
                    .tint(download.state.isActive ? Theme.received : .gray)
            }
            ViewThatFits(in: .horizontal) {
                HStack {
                    Text(download.amountLine)
                    Spacer(minLength: 12)
                    Text(download.text.eta).foregroundStyle(.secondary)
                }
                VStack(alignment: .leading) {
                    Text(download.amountLine)
                    if !download.text.eta.isEmpty { Text(download.text.eta).foregroundStyle(.secondary) }
                }
            }
            .font(.callout)
            .monospacedDigit()
            if let note = note(download) {
                Text(note).font(.footnote).foregroundStyle(.secondary)
            }
        }
    }
}

private struct HeroButtons: View {
    let item: DownloadItem
    let host: any DownloadHost

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack { buttons }
            VStack(alignment: .leading) { buttons }
        }
        .controlSize(.large)
        .buttonStyle(.bordered)
    }

    @ViewBuilder private var buttons: some View {
        if item.state.hasFile {
            Button("Open", systemImage: "arrow.up.forward.app") { host.open([item.id]) }
                .buttonStyle(.borderedProminent)
        }
        MainButton(item: item, host: host)
        if item.base.unpacked != nil {
            Button("Open Unpacked Folder", systemImage: "folder") { host.openUnpacked(item.id) }
        } else if item.base.canBeUnpacked {
            Button("Unpack", systemImage: "shippingbox") { host.downloads.perform(.unpack, on: [item.id]) }
        }
        if item.state == .queued, item.base.startAt != nil {
            Button("Change Time…", systemImage: "clock") { host.planStart(of: [item.id]) }
        }
        if item.state == .seeding {
            Button("Stop Seeding", systemImage: "stop.fill") { host.downloads.perform(.pause, on: [item.id]) }
        }
    }
}

/// A page came in place of the file, which often means that a video was wanted, or a click on that page.
private struct PageCard: View {
    let item: DownloadItem
    let host: any DownloadHost

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Label("This is a web page, not a file", systemImage: "globe").font(.headline)
            Text(
                host.abilities.fetchesVideos
                    ? "If it has a video, the app can look for it. Otherwise the download may start with a click there."
                    : "The download may start with a click there."
            )
            .fixedSize(horizontal: false, vertical: true)
            ViewThatFits(in: .horizontal) {
                HStack { steps }
                VStack(alignment: .leading) { steps }
            }
        }
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder private var steps: some View {
        if host.abilities.fetchesVideos {
            Button("Look for a Video", systemImage: "film") { host.downloads.lookForVideo(item.id) }
                .buttonStyle(.borderedProminent)
        }
        Button("Open in Browser", systemImage: Advice.Step.openPage.symbol) { host.openPage(item.base.pageToOpen) }
            .buttonStyle(.bordered)
        #if os(macOS)
            Button("Show in Finder", systemImage: "magnifyingglass") { host.showFiles(of: [item.id]) }
                .buttonStyle(.bordered)
        #endif
    }
}

/// The reason, what it means, and the next step.
private struct FailureCard: View {
    let item: DownloadItem
    let host: any DownloadHost

    var body: some View {
        let download = item.download
        let advice = download.advice(host.abilities)
        VStack(alignment: .leading, spacing: 8) {
            if let request = download.request {
                Label(request, systemImage: "cursorarrow.click").font(.headline)
            } else {
                Label(download.reason, systemImage: "exclamationmark.triangle.fill")
                    .symbolRenderingMode(.multicolor)
                    .font(.headline)
                    .textSelection(.enabled)
            }
            if !advice.hint.isEmpty {
                Text(advice.hint).fixedSize(horizontal: false, vertical: true)
            }
            ViewThatFits(in: .horizontal) {
                HStack { steps(advice) }
                VStack(alignment: .leading) { steps(advice) }
            }
            if !download.amountLine.isEmpty {
                Text(download.amountLine).font(.callout).monospacedDigit().foregroundStyle(.secondary)
            }
        }
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder private func steps(_ advice: Advice) -> some View {
        ForEach(advice.steps, id: \.self) { step in
            if step == advice.steps.first {
                button(step).buttonStyle(.borderedProminent)
            } else {
                button(step).buttonStyle(.bordered)
            }
        }
    }

    private func button(_ step: Advice.Step) -> some View {
        Button(step.title, systemImage: step.symbol) { host.take(step, for: item.id) }
    }
}
