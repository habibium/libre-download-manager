import Foundation
import Observation

@MainActor
@Observable
public final class DownloadItem: Identifiable {
    public nonisolated let id: DownloadID
    /// Changes several times a second while the download runs. Views that read it are redrawn as
    /// often, so everything that only needs one of the others reads those.
    public private(set) var download: Download
    /// The same without mere progress: as it was when anything else changed last.
    public private(set) var base: Download
    public private(set) var filename: String
    public private(set) var state: DownloadState
    public private(set) var priority: DownloadPriority
    public private(set) var isVerified: Bool
    /// A web link can turn out to be a torrent.
    public private(set) var kind: DownloadKind

    init(_ download: Download) {
        id = download.id
        self.download = download
        base = download
        filename = download.filename
        state = download.state
        priority = download.priority
        isVerified = download.isVerified
        kind = download.kind
    }

    func update(_ new: Download) {
        if new.filename != filename { filename = new.filename }
        if new.state != state { state = new.state }
        if new.priority != priority { priority = new.priority }
        if new.isVerified != isVerified { isVerified = new.isVerified }
        if new.kind != kind { kind = new.kind }
        if !new.isSame(exceptProgress: base) { base = new }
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
    /// Without those that were just removed.
    public private(set) var items: [DownloadItem] = []
    /// What filter and search leave over.
    public private(set) var visible: [DownloadItem] = []
    public private(set) var canPauseAny = false
    public private(set) var canResumeAny = false
    public private(set) var canClear = false
    /// Something is running or being sent.
    public private(set) var isBusy = false
    /// Something would start if it were allowed to.
    public private(set) var hasWaiting = false
    /// The ids of the categories that have downloads.
    public private(set) var categories: Set<String> = []

    public var filter = DownloadFilter.all {
        didSet { if filter != oldValue { refresh() } }
    }
    /// Only this one, whatever `filter` says besides. `nil` for all.
    public var category: String? {
        didSet { if category != oldValue { refresh() } }
    }
    public var search = "" {
        didSet { if search != oldValue { refresh() } }
    }

    /// Removed here, but the engine does not know yet.
    @ObservationIgnored var hidden: Set<DownloadID> = [] {
        didSet { if hidden != oldValue { rebuild() } }
    }
    @ObservationIgnored private var all: [DownloadItem] = []
    @ObservationIgnored private var byID: [DownloadID: DownloadItem] = [:]

    public init() {}

    public subscript(id: DownloadID) -> DownloadItem? { byID[id] }

    /// For one switch per filter, as in a menu.
    public subscript(isFilteredBy filter: DownloadFilter) -> Bool {
        get { self.filter == filter }
        set { self.filter = filter }
    }

    public subscript(isInCategory category: String?) -> Bool {
        get { self.category == category }
        set { self.category = newValue ? category : nil }
    }

    public var isEmpty: Bool { items.isEmpty }

    /// Whether nothing but numbers of the known entry change.
    func isMereProgress(_ new: Download) -> Bool {
        byID[new.id]?.base.isSame(exceptProgress: new) ?? false
    }

    func upsert(_ download: Download) {
        if isMereProgress(download) {
            byID[download.id]?.update(download)
            return
        }
        insertOrUpdate(download)
        rebuild()
    }

    func remove(_ ids: Set<DownloadID>) {
        guard !ids.isDisjoint(with: byID.keys) else { return }
        for id in ids { byID[id] = nil }
        all.removeAll { ids.contains($0.id) }
        rebuild()
    }

    /// Takes a snapshot, oldest first. Entries that stay keep their object and with it their row.
    func replaceAll(_ downloads: [Download]) {
        let wanted = Set(downloads.map(\.id))
        all.removeAll { !wanted.contains($0.id) }
        byID = byID.filter { wanted.contains($0.key) }
        if all.isEmpty {
            all = downloads.reversed().map(DownloadItem.init)
            byID = Dictionary(uniqueKeysWithValues: all.map { ($0.id, $0) })
        } else {
            downloads.forEach(insertOrUpdate)
        }
        rebuild()
    }

    private func insertOrUpdate(_ download: Download) {
        if let known = byID[download.id] {
            known.update(download)
            return
        }
        let item = DownloadItem(download)
        byID[download.id] = item
        all.insert(item, at: all.firstIndex { $0.id < download.id } ?? all.endIndex)
    }

    private func rebuild() {
        set(\.items, all.filter { !hidden.contains($0.id) })
        refresh()
    }

    private func refresh() {
        let categories = Set(items.compactMap(\.base.category))
        if categories != self.categories { self.categories = categories }
        if let category, !categories.contains(category) {
            // Comes back here through `didSet`.
            self.category = nil
            return
        }
        let wanted = search.trimmingCharacters(in: .whitespaces)
        set(
            \.visible,
            items.filter { item in
                filter.accepts(item.state) && (category == nil || item.base.category == category)
                    && (wanted.isEmpty || item.filename.localizedCaseInsensitiveContains(wanted))
            })
        set(\.canPauseAny, items.contains { $0.state.canPause })
        set(\.canResumeAny, items.contains { $0.state == .paused })
        set(\.canClear, items.contains { $0.state.isFinished })
        set(\.isBusy, items.contains { $0.state.isActive || $0.state == .seeding })
        set(\.hasWaiting, items.contains { $0.state == .queued && $0.base.startAt == nil })
    }

    private func set(_ property: ReferenceWritableKeyPath<DownloadList, [DownloadItem]>, _ value: [DownloadItem]) {
        if self[keyPath: property].map(\.id) != value.map(\.id) { self[keyPath: property] = value }
    }

    private func set(_ property: ReferenceWritableKeyPath<DownloadList, Bool>, _ value: Bool) {
        if self[keyPath: property] != value { self[keyPath: property] = value }
    }
}
