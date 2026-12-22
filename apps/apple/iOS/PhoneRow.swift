import LdmKit
import LdmPhone
import SwiftUI
import UniformTypeIdentifiers

struct PhoneRow: View {
    let item: DownloadItem
    let downloads: DownloadsModel
    let isOnline: Bool
    let open: @MainActor (Download) -> Void
    let limit: @MainActor (Download) -> Void

    var body: some View {
        HStack(spacing: 12) {
            if item.state == .completed {
                Button {
                    open(item.download)
                } label: {
                    details
                }
                .buttonStyle(.plain)
                .accessibilityHint("Opens the file")
            } else {
                details
            }
            MainButton(item: item, downloads: downloads)
        }
        .swipeActions(edge: .trailing) {
            // Without the destructive role, which would hide the row before the user has confirmed.
            Button("Remove", systemImage: "trash") { perform(.remove) }
                .tint(.red)
        }
        .swipeActions(edge: .leading) {
            if item.state.canPause {
                Button("Pause", systemImage: "pause.fill") { perform(.pause) }
            } else if item.state.canResume {
                Button(item.state.resumeLabel, systemImage: "play.fill") { perform(.resume) }
                    .tint(.accentColor)
            }
        }
        .contextMenu { menu }
    }

    private var details: some View {
        HStack(spacing: 12) {
            Image(systemName: Self.symbol(for: item.filename))
                .font(.title2)
                .foregroundStyle(.secondary)
                .frame(width: 32)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(item.filename)
                    .lineLimit(2)
                    .truncationMode(.middle)
                DownloadProgress(item: item, note: note)
            }
            Spacer(minLength: 0)
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }

    private func note(on download: Download) -> LocalizedStringKey? {
        if !isOnline, download.state == .queued { return "Waiting for a network" }
        return download.continuesInBackground == false ? "Continues only while this app is open" : nil
    }

    @ViewBuilder private var menu: some View {
        Section {
            if item.state == .completed {
                Button("Open", systemImage: "eye") { open(item.download) }
                ShareLink(item: item.download.file)
            }
            if item.state.canPause {
                Button("Pause", systemImage: "pause") { perform(.pause) }
            }
            if item.state.canResume {
                Button(item.state.resumeLabel, systemImage: "play") { perform(.resume) }
            }
            if !item.state.isFinished {
                Button("Limit Speed…", systemImage: "speedometer") { limit(item.download) }
            }
        }
        Section {
            Button("Copy Link", systemImage: "doc.on.doc") { UIPasteboard.general.string = item.download.url }
        }
        Section {
            if item.state.canCancel {
                Button("Cancel", systemImage: "xmark") { perform(.cancel) }
            }
            Button("Remove From List", systemImage: "minus.circle") { perform(.remove) }
            if item.state == .completed {
                Button("Delete File", systemImage: "trash", role: .destructive) { perform(.deleteFile) }
            }
        }
    }

    private func perform(_ action: DownloadAction) {
        downloads.perform(action, on: [item.id])
    }

    private static func symbol(for filename: String) -> String {
        guard let type = UTType(filenameExtension: (filename as NSString).pathExtension) else { return "doc" }
        let symbols: [(UTType, String)] = [
            (.image, "photo"), (.movie, "film"), (.audio, "music.note"), (.archive, "doc.zipper"),
            (.diskImage, "externaldrive"), (.pdf, "doc.richtext"), (.text, "doc.text"),
        ]
        return symbols.first { type.conforms(to: $0.0) }?.1 ?? "doc"
    }
}

/// The action that is always in reach.
private struct MainButton: View {
    let item: DownloadItem
    let downloads: DownloadsModel

    var body: some View {
        Group {
            if item.state == .completed {
                ShareLink(item: item.download.file)
            } else if item.state.canPause {
                Button("Pause", systemImage: "pause.fill") { downloads.perform(.pause, on: [item.id]) }
            } else {
                Button(item.state.resumeLabel, systemImage: item.state == .paused ? "play.fill" : "arrow.clockwise") {
                    downloads.perform(.resume, on: [item.id])
                }
            }
        }
        .labelStyle(.iconOnly)
        .buttonStyle(.borderless)
        .frame(minWidth: 44, minHeight: 44)
    }
}
