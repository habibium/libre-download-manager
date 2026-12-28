import Foundation
import Observation

/// Applies settings as soon as they are changed, and follows changes made elsewhere. Everything in
/// `EngineSettings` can be read and changed directly, as in `editor.connections = 4`.
@MainActor
@Observable
@dynamicMemberLookup
public final class SettingsEditor {
    /// Turns a series of clicks into one update.
    static let settlingTime = Duration.milliseconds(250)

    /// What to show, including changes that the engine has not confirmed yet.
    public private(set) var values: EngineSettings
    // What is typed counts only once it is complete.
    public var limit: SpeedLimitField
    public var uploadLimit: SpeedLimitField
    public var slowLimit: SpeedLimitField
    public var proxy: ProxyFields
    public var command: CommandFields
    public var error: String?

    @ObservationIgnored private let engine: any Engine
    /// What the engine uses, as far as we know.
    @ObservationIgnored private var saved: EngineSettings
    /// `values` before the changes that are still to be sent.
    @ObservationIgnored private var base: EngineSettings
    @ObservationIgnored private var timer: Task<Void, Never>?
    @ObservationIgnored private var requests = 0

    public init(engine: any Engine, settings: EngineSettings) {
        self.engine = engine
        values = settings
        saved = settings
        base = settings
        limit = SpeedLimitField(settings.speedLimit)
        uploadLimit = SpeedLimitField(settings.uploadLimit)
        slowLimit = SpeedLimitField(settings.slowLimit)
        proxy = ProxyFields(settings.proxy)
        command = CommandFields(settings.runAfter)
    }

    public subscript<Value: Equatable>(dynamicMember setting: WritableKeyPath<EngineSettings, Value>) -> Value {
        get { values[keyPath: setting] }
        set { set(setting, newValue) }
    }

    func set<Value: Equatable>(_ setting: WritableKeyPath<EngineSettings, Value>, _ value: Value) {
        guard values[keyPath: setting] != value else { return }
        values[keyPath: setting] = value
        timer?.cancel()
        timer = Task { [weak self] in
            try? await Task.sleep(for: Self.settlingTime)
            if !Task.isCancelled { await self?.flush() }
        }
    }

    /// Call when the user has finished typing or used a switch.
    public func applyLimits() {
        limit.tidy()
        uploadLimit.tidy()
        slowLimit.tidy()
        if let value = limit.value { set(\.speedLimit, value) }
        if let value = uploadLimit.value { set(\.uploadLimit, value) }
        if let value = slowLimit.value { set(\.slowLimit, value) }
    }

    /// Leaves an incomplete address alone and says what is wrong with it.
    public func applyProxy() {
        do throws(EngineError) {
            set(\.proxy, try proxy.settings())
        } catch {
            self.error = error.message
        }
    }

    public func applyCommand() {
        set(\.runAfter, command.words)
    }

    /// For a view that closes: takes what is complete and drops the rest without a word.
    public func applyFields() {
        applyLimits()
        applyCommand()
        if let proxy = try? proxy.settings() { set(\.proxy, proxy) }
    }

    /// Ignored while changes made here are on their way: the older value would jump back.
    public func follow(_ settings: EngineSettings) {
        saved = settings
        if requests == 0, timer == nil { show(settings) }
    }

    /// Sends what has not been sent yet, for example because the window closes.
    public func flush() async {
        timer?.cancel()
        timer = nil
        let change = SettingsChange(from: base, to: values)
        guard !change.isEmpty else { return }
        base = values
        requests += 1
        do {
            saved = try await engine.updateSettings(change)
        } catch {
            self.error = error.message
        }
        requests -= 1
        follow(saved)
    }

    private func show(_ settings: EngineSettings) {
        if settings.speedLimit != values.speedLimit { limit = SpeedLimitField(settings.speedLimit) }
        if settings.uploadLimit != values.uploadLimit { uploadLimit = SpeedLimitField(settings.uploadLimit) }
        if settings.slowLimit != values.slowLimit { slowLimit = SpeedLimitField(settings.slowLimit) }
        if settings.proxy != values.proxy { proxy = ProxyFields(settings.proxy) }
        if settings.runAfter != values.runAfter { command = CommandFields(settings.runAfter) }
        if settings != values { values = settings }
        base = settings
    }
}

/// Addresses in the settings that can be arranged by hand.
public enum AddressList: Sendable {
    /// Of services that pass on files of GitHub.
    case proxies
    /// Of lists with trackers.
    case trackers

    public var setting: WritableKeyPath<EngineSettings, [String]> & Sendable {
        switch self {
        case .proxies: \.githubProxies
        case .trackers: \.trackerLists
        }
    }

    var usual: [String] {
        switch self {
        case .proxies: EngineSettings.usualProxies
        case .trackers: EngineSettings.usualTrackerLists
        }
    }

    var most: Int {
        switch self {
        case .proxies: EngineSettings.mostProxies
        case .trackers: EngineSettings.mostTrackerLists
        }
    }

    var complaint: String {
        switch self {
        case .proxies: "Enter the address of a proxy, such as “https://gh-proxy.com”"
        case .trackers: "Enter the address of a list, such as “https://example.org/trackers.txt”"
        }
    }
}

extension SettingsEditor {
    public subscript(list: AddressList) -> [String] {
        get { values[keyPath: list.setting] }
        set { set(list.setting, newValue) }
    }

    public func canAdd(to list: AddressList) -> Bool { self[list].count < list.most }
    public func isUsual(_ list: AddressList) -> Bool { self[list] == list.usual }
    public func restore(_ list: AddressList) { self[list] = list.usual }

    /// Returns whether `address` makes sense. Without "https://" it gets that.
    public func add(_ address: String, to list: AddressList) -> Bool {
        var address = address.trimmingCharacters(in: .whitespaces)
        if !address.contains("://") { address = "https://" + address }
        while address.hasSuffix("/") { address.removeLast() }
        guard Links.isWebLink(address) else {
            error = list.complaint
            return false
        }
        if !self[list].contains(address) { self[list].append(address) }
        return true
    }

    public func remove(at offsets: IndexSet, from list: AddressList) {
        self[list] = Self.removing(offsets, from: self[list])
    }

    public func move(from offsets: IndexSet, to destination: Int, in list: AddressList) {
        self[list] = Self.moving(offsets, to: destination, in: self[list])
    }

    private static func removing<Item>(_ offsets: IndexSet, from items: [Item]) -> [Item] {
        items.indices.filter { !offsets.contains($0) }.map { items[$0] }
    }

    private static func moving<Item>(_ offsets: IndexSet, to destination: Int, in items: [Item]) -> [Item] {
        let before = items.indices.prefix(destination).filter { !offsets.contains($0) }.map { items[$0] }
        let after = items.indices.dropFirst(destination).filter { !offsets.contains($0) }.map { items[$0] }
        return before + offsets.map { items[$0] } + after
    }

    // MARK: Categories

    public var canAddCategory: Bool { self.categories.count < EngineSettings.mostCategories }
    public var hasUsualCategories: Bool { self.categories == FileCategory.usual }
    public func restoreCategories() { self.categories = FileCategory.usual }

    /// In the place of the one with the same id, or as the last one.
    public func save(_ category: FileCategory) {
        if let index = self.categories.firstIndex(where: { $0.id == category.id }) {
            self.categories[index] = category
        } else {
            self.categories.append(category)
        }
    }

    public func removeCategory(_ id: String) {
        self.categories.removeAll { $0.id == id }
    }

    public func moveCategories(from offsets: IndexSet, to destination: Int) {
        self.categories = Self.moving(offsets, to: destination, in: self.categories)
    }
}
