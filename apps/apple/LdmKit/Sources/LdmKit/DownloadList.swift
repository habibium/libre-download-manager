import Foundation
import Observation

@MainActor
@Observable
public final class DownloadItem: Identifiable {
    public nonisolated let id: DownloadID
    /// Changes several times a second while the download runs. Views that read it are redrawn as
    /// often, so everything that only needs the name or state reads those.
    public private(set) var download: Download
    public private(set) var filename: String
    public private(set) var state: DownloadState

    init(_ download: Download) {
        id = download.id
        self.download = download
        filename = download.filename
        state = download.state
    }

    func update(_ new: Download) {
        if new.filename != filename { filename = new.filename }
        if new.state != state { state = new.state }
        if new != download { download = new }
    }
}

public enum DownloadFilter: String, CaseIterable, Sendable {
    case all
    case active
    case finished

    func accepts(_ state: DownloadState) -> Bool {
        switch self {
        case .all: true
        case .active: !state.isFinished
        case .finished: state.isFinished
        }
    }
}

/// The downloads, newest first. Progress changes the items but never the arrays, so a view of the
/// list is only rebuilt when entries come, go or change their state.
@MainActor
@Observable
public final class DownloadList {
    public private(set) var items: [DownloadItem] = []
    /// What filter and search leave over.
    public private(set) var visible: [DownloadItem] = []
    public private(set) var canPauseAny = false
    public private(set) var canResumeAny = false
    public private(set) var canClear = false

    public var filter = DownloadFilter.all {
        didSet { if filter != oldValue { refresh() } }
    }
    public var search = "" {
        didSet { if search != oldValue { refresh() } }
    }

    /// For one switch per filter, as in a menu.
    public subscript(isFilteredBy filter: DownloadFilter) -> Bool {
        get { self.filter == filter }
        set { self.filter = filter }
    }

    @ObservationIgnored private var byID: [DownloadID: DownloadItem] = [:]

    public init() {}

    public subscript(id: DownloadID) -> DownloadItem? { byID[id] }

    public var isEmpty: Bool { items.isEmpty }

    /// Whether `new` differs from the known entry in nothing that moves it between filters or
    /// changes what can be done with it.
    func isMereProgress(_ new: Download) -> Bool {
        guard let known = byID[new.id] else { return false }
        return known.state == new.state && known.filename == new.filename
    }

    func upsert(_ download: Download) {
        if isMereProgress(download) {
            byID[download.id]?.update(download)
            return
        }
        insertOrUpdate(download)
        refresh()
    }

    func remove(_ id: DownloadID) {
        guard byID.removeValue(forKey: id) != nil else { return }
        items.removeAll { $0.id == id }
        refresh()
    }

    /// Takes a snapshot, oldest first. Entries that stay keep their object and with it their row.
    func replaceAll(_ downloads: [Download]) {
        let wanted = Set(downloads.map(\.id))
        if items.contains(where: { !wanted.contains($0.id) }) {
            items.removeAll { !wanted.contains($0.id) }
            byID = byID.filter { wanted.contains($0.key) }
        }
        if items.isEmpty {
            let new = downloads.reversed().map(DownloadItem.init)
            byID = Dictionary(uniqueKeysWithValues: new.map { ($0.id, $0) })
            items = new
        } else {
            downloads.forEach(insertOrUpdate)
        }
        refresh()
    }

    private func insertOrUpdate(_ download: Download) {
        if let known = byID[download.id] {
            known.update(download)
            return
        }
        let item = DownloadItem(download)
        byID[download.id] = item
        items.insert(item, at: items.firstIndex { $0.id < download.id } ?? items.endIndex)
    }

    private func refresh() {
        let wanted = search.trimmingCharacters(in: .whitespaces)
        let new = items.filter { item in
            filter.accepts(item.state) && (wanted.isEmpty || item.filename.localizedCaseInsensitiveContains(wanted))
        }
        if new.map(\.id) != visible.map(\.id) { visible = new }
        set(\.canPauseAny, items.contains { $0.state.canPause })
        set(\.canResumeAny, items.contains { $0.state == .paused })
        set(\.canClear, items.contains { $0.state.isFinished })
    }

    private func set(_ property: ReferenceWritableKeyPath<DownloadList, Bool>, _ value: Bool) {
        if self[keyPath: property] != value { self[keyPath: property] = value }
    }
}
