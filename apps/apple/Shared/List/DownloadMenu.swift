import LdmKit
import SwiftUI

/// What can be done with `ids`. The menu bar always shows everything, with shortcuts.
struct DownloadMenu: View {
    let host: any DownloadHost
    let ids: Set<DownloadID>
    var isInMenuBar = false

    private var downloads: DownloadsModel { host.downloads }

    var body: some View {
        FileItems(menu: self)
        TransferItems(menu: self)
        QueueItems(menu: self)
        PlaceItems(menu: self)
        Section {
            if shows(.cancel) {
                Button("Cancel", systemImage: "xmark") { downloads.perform(.cancel, on: ids) }
                    .disabled(!isPossible(.cancel))
            }
            Button("Remove From List", systemImage: "minus.circle") { downloads.perform(.remove, on: ids) }
                .disabled(!isPossible(.remove))
            if shows(.removeWithFile) {
                Button(deleteLabel, systemImage: "trash") { downloads.perform(.removeWithFile, on: ids) }
                    .disabled(!isPossible(.removeWithFile))
            }
        }
    }

    fileprivate func isPossible(_ action: DownloadAction) -> Bool {
        !downloads.targets(of: action, in: ids).isEmpty
    }

    fileprivate func shows(_ action: DownloadAction) -> Bool { isInMenuBar || isPossible(action) }

    /// For what takes one at a time.
    fileprivate func single(_ action: DownloadAction) -> Download? {
        ids.count == 1 ? downloads.targets(of: action, in: ids).first?.base : nil
    }

    fileprivate func shortcut(_ key: KeyEquivalent, _ modifiers: EventModifiers = .command) -> KeyboardShortcut? {
        isInMenuBar ? KeyboardShortcut(key, modifiers: modifiers) : nil
    }

    private var deleteLabel: String {
        #if os(macOS)
            "Move to Trash"
        #else
            ids.count > 1 ? "Delete Files" : "Delete File"
        #endif
    }
}

/// The finished file and what is in it.
private struct FileItems: View {
    let menu: DownloadMenu

    var body: some View {
        let (host, ids) = (menu.host, menu.ids)
        let hasFiles = menu.isPossible(.removeWithFile)
        Section {
            if menu.shows(.removeWithFile) {
                Button("Open", systemImage: "arrow.up.forward.app") { host.open(ids) }
                    .keyboardShortcut(menu.shortcut("o"))
                    .disabled(!hasFiles)
                #if os(macOS)
                    Button("Show in Finder", systemImage: "magnifyingglass") { host.showFiles(of: ids) }
                        .keyboardShortcut(menu.shortcut("r"))
                        .disabled(!hasFiles)
                #else
                    if let file = host.downloads.targets(of: .removeWithFile, in: ids).first?.base.file {
                        ShareLink(item: file)
                    }
                #endif
            }
            if let unpacked = menu.single(.openUnpacked) {
                Button("Open Unpacked Folder", systemImage: "folder") { host.openUnpacked(unpacked.id) }
            } else if menu.shows(.unpack) {
                Button("Unpack", systemImage: "shippingbox") { host.downloads.perform(.unpack, on: ids) }
                    .disabled(!menu.isPossible(.unpack))
            }
            if host.abilities.fetchesVideos, let page = menu.single(.lookForVideo) {
                Button("Look for a Video", systemImage: "film") { host.downloads.lookForVideo(page.id) }
            }
        }
    }
}

/// Pausing, going on, and when.
private struct TransferItems: View {
    let menu: DownloadMenu

    private var downloads: DownloadsModel { menu.host.downloads }

    var body: some View {
        let (host, ids) = (menu.host, menu.ids)
        Section {
            if menu.shows(.pause) {
                Button(label(.pause, \.pauseLabel, "Pause"), systemImage: "pause") {
                    downloads.perform(.pause, on: ids)
                }
                .keyboardShortcut(menu.shortcut("."))
                .disabled(!menu.isPossible(.pause))
            }
            if menu.shows(.resume) {
                Button(label(.resume, \.resumeLabel, "Resume"), systemImage: "play") {
                    downloads.perform(.resume, on: ids)
                }
                .keyboardShortcut(menu.shortcut("/"))
                .disabled(!menu.isPossible(.resume))
            }
            if menu.shows(.startNow) {
                Button("Start Now", systemImage: "play") { downloads.perform(.startNow, on: ids) }
                    .disabled(!menu.isPossible(.startNow))
            }
            if menu.shows(.startLater) {
                let isPlanned = downloads.targets(of: .startLater, in: ids).contains { $0.base.startAt != nil }
                Button(isPlanned ? "Change Time…" : "Start Later…", systemImage: "clock") { host.planStart(of: ids) }
                    .disabled(!menu.isPossible(.startLater))
            }
        }
        Section {
            if let download = menu.single(.renewLink) {
                if download.advice(host.abilities).steps.contains(.newLink) {
                    Button("Get New Link", systemImage: "link.badge.plus") { host.take(.newLink, for: download.id) }
                }
                Button("Enter New Link…", systemImage: "link") { host.enterLink(for: download.id) }
            }
        }
    }

    /// The one that fits all, or `other`.
    private func label(_ action: DownloadAction, _ name: KeyPath<DownloadState, String>, _ other: String) -> String {
        let labels = Set(downloads.targets(of: action, in: menu.ids).map { $0.state[keyPath: name] })
        return labels.count == 1 ? labels.first! : other
    }
}

private struct QueueItems: View {
    let menu: DownloadMenu

    var body: some View {
        let (host, ids) = (menu.host, menu.ids)
        Section {
            if menu.shows(.moveInQueue) {
                Menu("Queue", systemImage: "list.number") {
                    ForEach(QueueMove.allCases, id: \.self) { place in
                        Button(place.title, systemImage: place.symbol) { host.downloads.move(ids, to: place) }
                    }
                }
                .disabled(!menu.isPossible(.moveInQueue))
            }
            if menu.shows(.limitSpeed) {
                Menu("Priority", systemImage: "chevron.up.chevron.down") {
                    PriorityItems(downloads: host.downloads, ids: ids)
                    if menu.isInMenuBar {
                        Divider()
                        Button("Raise") { host.downloads.raisePriority(of: ids) }
                            .keyboardShortcut(.upArrow, modifiers: [.command, .option])
                        Button("Lower") { host.downloads.lowerPriority(of: ids) }
                            .keyboardShortcut(.downArrow, modifiers: [.command, .option])
                    }
                }
                .disabled(!menu.isPossible(.limitSpeed))
                Button("Limit Speed…", systemImage: "gauge.with.dots.needle.33percent") { host.limitSpeed(of: ids) }
                    .disabled(!menu.isPossible(.limitSpeed))
            }
        }
    }
}

/// Name, folder and address.
private struct PlaceItems: View {
    let menu: DownloadMenu

    var body: some View {
        let (host, ids) = (menu.host, menu.ids)
        Section {
            if menu.isInMenuBar || menu.single(.rename) != nil {
                Button("Rename…", systemImage: "pencil") { if let id = ids.first { host.rename(id) } }
                    .disabled(menu.single(.rename) == nil)
            }
            if menu.shows(.rename) {
                Button("Move to Folder…", systemImage: "folder") { host.chooseFolder(for: ids, retries: false) }
                    .disabled(!menu.isPossible(.rename))
            }
            Button(copyLabel, systemImage: "doc.on.doc") { host.copyLinks(of: ids) }
                .keyboardShortcut(menu.shortcut("c", [.command, .shift]))
                .disabled(!menu.isPossible(.remove))
        }
    }

    private var copyLabel: String {
        if menu.ids.count > 1 { return "Copy Links" }
        let kind = menu.ids.first.flatMap { menu.host.downloads.list[$0]?.kind }
        return kind == .torrent ? "Copy Magnet Link" : "Copy Link"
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
