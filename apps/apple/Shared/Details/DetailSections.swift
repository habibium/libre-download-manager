import LdmKit
import SwiftUI

struct SpeedSection: View {
    let item: DownloadItem
    let details: DetailsModel

    var body: some View {
        if let graph = details.speed {
            Section("Speed") {
                VStack(alignment: .leading, spacing: 14) {
                    SpeedFigures(item: item, details: details, isSending: !graph.sent.isEmpty, isLive: graph.isLive)
                    SpeedChart(graph: graph)
                }
                .padding(.vertical, 4)
            }
        }
    }
}

private struct SpeedFigures: View {
    let item: DownloadItem
    let details: DetailsModel
    let isSending: Bool
    let isLive: Bool

    var body: some View {
        let download = item.download
        let isComplete = download.state == .seeding
        let now: [Figure?] = [
            isLive && !isComplete
                ? Figure(
                    title: isSending ? "Receiving" : "Now", value: Format.speed(download.speed),
                    key: isSending ? .received : nil) : nil,
            isLive && (isSending || isComplete)
                ? Figure(title: "Sending", value: Format.speed(download.uploadSpeed), key: .sent) : nil,
        ]
        Figures(
            figures: now.compactMap(\.self) + [
                Figure(title: "Average", value: Format.speed(details.averageSpeed)),
                Figure(title: "Highest", value: Format.speed(details.peakSpeed)),
            ])
    }
}

struct PartsSection: View {
    let details: DetailsModel

    var body: some View {
        if let map = details.map {
            Section("Parts") {
                PartMapView(map: map).padding(.vertical, 4)
            }
        }
    }
}

struct SourcesSection: View {
    let details: DetailsModel

    var body: some View {
        if !details.sources.isEmpty {
            Section("Sources") {
                ForEach(details.sources) { SourceRow(source: $0) }
            }
        }
    }
}

private struct SourceRow: View {
    let source: SourceSummary

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: source.hasTrouble ? "exclamationmark.triangle" : "server.rack")
                .foregroundStyle(.secondary)
                .frame(width: 22)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline) {
                    Text(source.host).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 8)
                    if let speed = source.speed { Text(speed).monospacedDigit().fixedSize() }
                }
                HStack(alignment: .firstTextBaseline) {
                    Text(source.description)
                    Spacer(minLength: 8)
                    if let share = source.share {
                        Text(Format.percent(share))
                            .monospacedDigit()
                            .fixedSize()
                            .accessibilityLabel("\(Format.percent(share)) of the file")
                    }
                }
                .font(.caption)
                .foregroundStyle(.secondary)
                if let share = source.share {
                    ProgressView(value: share).progressViewStyle(.linear).accessibilityHidden(true)
                }
            }
        }
        .accessibilityElement(children: .combine)
    }
}

struct FilesSection: View {
    let details: DetailsModel

    var body: some View {
        if let files = details.files {
            Section {
                FileRows(tree: files, showsProgress: true, toggle: details.toggle, toggleOpen: details.toggleOpen)
            } header: {
                Text("Files")
            } footer: {
                Text(files.chosen.isEmpty ? "Choose at least one file" : files.summary)
            }
        }
    }
}

struct PeersSection: View {
    /// More would push everything else off the page.
    private static let few = 6

    let details: DetailsModel
    @State private var showsAll = false

    var body: some View {
        if details.knownPeers > 0 {
            Section {
                ForEach(showsAll ? details.peers : Array(details.peers.prefix(Self.few)), id: \.address) { peer in
                    PeerRow(peer: peer)
                }
                if details.peers.count > Self.few {
                    Button(showsAll ? "Show Fewer" : "Show All \(details.peers.count)") { showsAll.toggle() }
                }
            } header: {
                Text("Peers")
            } footer: {
                Text("\(details.peers.count) connected of \(details.knownPeers) known")
            }
        }
    }
}

private struct PeerRow: View {
    let peer: Peer

    var body: some View {
        HStack {
            VStack(alignment: .leading, spacing: 1) {
                Text(peer.address).monospacedDigit()
                Text("\(peer.client.isEmpty ? "Unknown program" : peer.client) · has \(Format.percent(peer.progress))")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer(minLength: 8)
            VStack(alignment: .trailing, spacing: 1) {
                if peer.speed > 0 { Text("\(Format.speed(peer.speed)) received") }
                if peer.uploadSpeed > 0 { Text("\(Format.speed(peer.uploadSpeed)) sent") }
            }
            .font(.caption)
            .monospacedDigit()
        }
        .lineLimit(1)
        .accessibilityElement(children: .combine)
    }
}

struct AboutSection: View {
    let item: DownloadItem
    let details: DetailsModel
    let host: any DownloadHost

    var body: some View {
        Section("About") {
            LabeledContent("Folder") {
                HStack {
                    Text(host.folderName(item.download.directory))
                        .lineLimit(2)
                        .truncationMode(.middle)
                        .help(item.download.directory)
                    #if os(macOS)
                        Button("Open Folder", systemImage: "folder") { host.openFolder(of: item.id) }
                            .labelStyle(.iconOnly)
                            .buttonStyle(.borderless)
                            .help("Open folder")
                    #endif
                }
            }
            ForEach(Fact.about(item.download, details)) { fact in
                FactRow(fact: fact, copy: { host.copy($0) })
            }
        }
    }
}

private struct FactRow: View {
    let fact: Fact
    let copy: @MainActor (String) -> Void

    var body: some View {
        if fact.isCopyable || fact.value.count > 40 {
            HStack(alignment: .top) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(fact.title)
                    Text(fact.value)
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                        .lineLimit(6)
                        .truncationMode(.middle)
                }
                Spacer(minLength: 8)
                if fact.isCopyable {
                    Button("Copy \(fact.title)", systemImage: "doc.on.doc") { copy(fact.value) }
                        .labelStyle(.iconOnly)
                        .buttonStyle(.borderless)
                        .help("Copy")
                }
            }
        } else {
            LabeledContent(fact.title, value: fact.value)
        }
    }
}
