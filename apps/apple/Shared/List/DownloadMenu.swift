import LdmKit
import SwiftUI

/// What can be done with `ids`. The menu bar always shows everything, with shortcuts.
struct DownloadMenu: View {
    let host: any DownloadHost
    let ids: Set<DownloadID>
    var isInMenuBar = false

    private var downloads: DownloadsModel { host.downloads }

    var body: some View {
        let hasFiles = isPossible(.removeWithFile)
        Section {
            if isInMenuBar || hasFiles {
                Button("Open", systemImage: "arrow.up.forward.app") { host.open(ids) }
                    .keyboardShortcut(shortcut("o"))
                    .disabled(!hasFiles)
                #if os(macOS)
                    Button("Show in Finder", systemImage: "magnifyingglass") { host.showFiles(of: ids) }
                        .keyboardShortcut(shortcut("r"))
                        .disabled(!hasFiles)
                #else
                    if let file = downloads.targets(of: .removeWithFile, in: ids).first?.download.file {
                        ShareLink(item: file)
                    }
                #endif
            }
        }
        Section {
            if isInMenuBar || isPossible(.pause) {
                Button(pauseLabel, systemImage: "pause") { downloads.perform(.pause, on: ids) }
                    .keyboardShortcut(shortcut("."))
                    .disabled(!isPossible(.pause))
            }
            if isInMenuBar || isPossible(.resume) {
                Button(resumeLabel, systemImage: "play") { downloads.perform(.resume, on: ids) }
                    .keyboardShortcut(shortcut("/"))
                    .disabled(!isPossible(.resume))
            }
        }
        Section {
            if isInMenuBar || isPossible(.limitSpeed) {
                Menu("Priority", systemImage: "chevron.up.chevron.down") {
                    PriorityItems(downloads: downloads, ids: ids)
                    if isInMenuBar {
                        Divider()
                        Button("Raise") { downloads.raisePriority(of: ids) }
                            .keyboardShortcut(.upArrow, modifiers: [.command, .option])
                        Button("Lower") { downloads.lowerPriority(of: ids) }
                            .keyboardShortcut(.downArrow, modifiers: [.command, .option])
                    }
                }
                .disabled(!isPossible(.limitSpeed))
                Button("Limit Speed…", systemImage: "gauge.with.dots.needle.33percent") { host.limitSpeed(of: ids) }
                    .disabled(!isPossible(.limitSpeed))
            }
        }
        Section {
            Button(copyLabel, systemImage: "doc.on.doc") { host.copyLinks(of: ids) }
                .keyboardShortcut(shortcut("c", [.command, .shift]))
                .disabled(!isPossible(.remove))
        }
        Section {
            if isInMenuBar || isPossible(.cancel) {
                Button("Cancel", systemImage: "xmark") { downloads.perform(.cancel, on: ids) }
                    .disabled(!isPossible(.cancel))
            }
            Button("Remove From List", systemImage: "minus.circle") { downloads.perform(.remove, on: ids) }
                .disabled(!isPossible(.remove))
            if isInMenuBar || hasFiles {
                Button(deleteLabel, systemImage: "trash") { downloads.perform(.removeWithFile, on: ids) }
                    .disabled(!hasFiles)
            }
        }
    }

    private func isPossible(_ action: DownloadAction) -> Bool {
        !downloads.targets(of: action, in: ids).isEmpty
    }

    /// The one that fits all, or `other`.
    private func label(_ action: DownloadAction, _ name: KeyPath<DownloadState, String>, _ other: String) -> String {
        let labels = Set(downloads.targets(of: action, in: ids).map { $0.state[keyPath: name] })
        return labels.count == 1 ? labels.first! : other
    }

    private var pauseLabel: String { label(.pause, \.pauseLabel, "Pause") }
    private var resumeLabel: String { label(.resume, \.resumeLabel, "Resume") }

    private var copyLabel: String {
        if ids.count > 1 { return "Copy Links" }
        return ids.first.flatMap { downloads.list[$0]?.download.kind } == .torrent ? "Copy Magnet Link" : "Copy Link"
    }

    private var deleteLabel: String {
        #if os(macOS)
            "Move to Trash"
        #else
            ids.count > 1 ? "Delete Files" : "Delete File"
        #endif
    }

    private func shortcut(_ key: KeyEquivalent, _ modifiers: EventModifiers = .command) -> KeyboardShortcut? {
        isInMenuBar ? KeyboardShortcut(key, modifiers: modifiers) : nil
    }
}

struct PriorityItems: View {
    @Bindable var downloads: DownloadsModel
    let ids: Set<DownloadID>

    var body: some View {
        ForEach(DownloadPriority.allCases, id: \.self) { priority in
            Toggle(priority.title, isOn: $downloads[priority, of: ids])
        }
    }
}
