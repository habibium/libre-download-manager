import AppKit
import LdmKit
import SwiftUI
import UniformTypeIdentifiers

struct DownloadRow: View {
    let item: DownloadItem
    let app: AppModel

    var body: some View {
        HStack(spacing: 12) {
            Image(nsImage: Self.icon(for: item.filename))
                .resizable()
                .frame(width: 32, height: 32)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(item.filename)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(item.filename)
                DownloadProgress(item: item)
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 0)
            MainButton(item: item, app: app)
        }
        .padding(.vertical, 6)
    }

    /// The icon the Finder will show.
    private static func icon(for filename: String) -> NSImage {
        let type = UTType(filenameExtension: (filename as NSString).pathExtension)
        return NSWorkspace.shared.icon(for: type ?? .data)
    }
}

/// The action that is always in reach.
private struct MainButton: View {
    let item: DownloadItem
    let app: AppModel

    var body: some View {
        switch item.state {
        case .completed:
            button("Show in Finder", "magnifyingglass") { app.showInFinder([item.id]) }
        case .paused:
            button("Resume", "play.fill") { app.downloads.perform(.resume, on: [item.id]) }
        case .failed, .cancelled:
            button(item.state.resumeLabel, "arrow.clockwise") { app.downloads.perform(.resume, on: [item.id]) }
        default:
            button("Pause", "pause.fill") { app.downloads.perform(.pause, on: [item.id]) }
        }
    }

    private func button(_ title: String, _ symbol: String, action: @escaping @MainActor () -> Void) -> some View {
        Button(title, systemImage: symbol, action: action)
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .help(title)
    }
}

/// What can be done with `ids`. The menu bar always shows everything, with shortcuts.
struct DownloadMenu: View {
    let app: AppModel
    let ids: Set<DownloadID>
    var isInMenuBar = false

    private var downloads: DownloadsModel { app.downloads }

    var body: some View {
        let isCompleted = isPossible(.deleteFile)
        Section {
            if isInMenuBar || isCompleted {
                Button("Open") { app.open(ids) }
                    .keyboardShortcut(shortcut("o"))
                    .disabled(!isCompleted)
                Button("Show in Finder") { app.showInFinder(ids) }
                    .keyboardShortcut(shortcut("r"))
                    .disabled(!isCompleted)
            }
        }
        Section {
            if isInMenuBar || isPossible(.pause) {
                Button("Pause") { downloads.perform(.pause, on: ids) }
                    .keyboardShortcut(shortcut("."))
                    .disabled(!isPossible(.pause))
            }
            if isInMenuBar || isPossible(.resume) {
                Button(resumeLabel) { downloads.perform(.resume, on: ids) }
                    .keyboardShortcut(shortcut("/"))
                    .disabled(!isPossible(.resume))
            }
            if isInMenuBar || isPossible(.limitSpeed) {
                Button("Limit Speed…") { app.limitSpeed(of: ids) }
                    .disabled(!isPossible(.limitSpeed))
            }
        }
        Section {
            Button(ids.count > 1 ? "Copy Links" : "Copy Link") { app.copyLinks(of: ids) }
                .keyboardShortcut(shortcut("c", [.command, .shift]))
                .disabled(!isPossible(.remove))
        }
        Section {
            if isInMenuBar || isPossible(.cancel) {
                Button("Cancel") { downloads.perform(.cancel, on: ids) }
                    .disabled(!isPossible(.cancel))
            }
            Button("Remove From List") { downloads.perform(.remove, on: ids) }
                .disabled(!isPossible(.remove))
            if isInMenuBar || isCompleted {
                Button("Move to Trash") { downloads.perform(.deleteFile, on: ids) }
                    .disabled(!isCompleted)
            }
        }
    }

    private func isPossible(_ action: DownloadAction) -> Bool {
        !downloads.targets(of: action, in: ids).isEmpty
    }

    private var resumeLabel: String {
        let labels = Set(downloads.targets(of: .resume, in: ids).map(\.state.resumeLabel))
        return labels.count == 1 ? labels.first! : "Resume"
    }

    private func shortcut(_ key: KeyEquivalent, _ modifiers: EventModifiers = .command) -> KeyboardShortcut? {
        isInMenuBar ? KeyboardShortcut(key, modifiers: modifiers) : nil
    }
}
