import Foundation
import Observation

/// Applies settings as soon as they are changed, and follows changes made elsewhere.
@MainActor
@Observable
public final class SettingsEditor {
    /// Turns a series of clicks into one update.
    static let settlingTime = Duration.milliseconds(250)

    /// What to show, including changes that the engine has not confirmed yet.
    public private(set) var values: EngineSettings
    public var limit: SpeedLimitField
    public var uploadLimit: SpeedLimitField
    public var error: String?

    @ObservationIgnored private let engine: any Engine
    /// What the engine uses, as far as we know.
    @ObservationIgnored private var saved: EngineSettings
    @ObservationIgnored private var unsent = SettingsChange()
    @ObservationIgnored private var timer: Task<Void, Never>?
    @ObservationIgnored private var requests = 0

    public init(engine: any Engine, settings: EngineSettings) {
        self.engine = engine
        values = settings
        saved = settings
        limit = SpeedLimitField(settings.speedLimit)
        uploadLimit = SpeedLimitField(settings.uploadLimit)
    }

    public var downloadDirectory: String {
        get { values.downloadDirectory }
        set { change(\.downloadDirectory, \.downloadDirectory, newValue) }
    }

    public var connections: Int {
        get { values.connections }
        set { change(\.connections, \.connections, newValue) }
    }

    public var maxConcurrent: Int {
        get { values.maxConcurrent }
        set { change(\.maxConcurrent, \.maxConcurrent, newValue) }
    }

    public var maxRetries: Int {
        get { values.maxRetries }
        set { change(\.maxRetries, \.maxRetries, newValue) }
    }

    public var usesMirrors: Bool {
        get { values.usesMirrors }
        set { change(\.usesMirrors, \.usesMirrors, newValue) }
    }

    public var seedRatio: Int {
        get { values.seedRatio }
        set { change(\.seedRatio, \.seedRatio, newValue) }
    }

    public var torrentPort: Int {
        get { values.torrentPort }
        set { change(\.torrentPort, \.torrentPort, newValue) }
    }

    public var usesUPnP: Bool {
        get { values.usesUPnP }
        set { change(\.usesUPnP, \.usesUPnP, newValue) }
    }

    public var proxies: [String] { values.githubProxies }
    public var canAddProxy: Bool { proxies.count < EngineSettings.mostProxies }

    /// Returns whether `address` was a new one that makes sense. Without "https://" it gets that.
    public func addProxy(_ address: String) -> Bool {
        var address = address.trimmingCharacters(in: .whitespaces)
        if !address.contains("://") { address = "https://" + address }
        while address.hasSuffix("/") { address.removeLast() }
        guard Links.isWebLink(address) else {
            error = "Enter the address of a proxy, such as “https://gh-proxy.com”"
            return false
        }
        if !proxies.contains(address) { change(\.githubProxies, \.githubProxies, proxies + [address]) }
        return true
    }

    public func removeProxies(at offsets: IndexSet) {
        change(\.githubProxies, \.githubProxies, proxies.indices.filter { !offsets.contains($0) }.map { proxies[$0] })
    }

    public func moveProxies(from offsets: IndexSet, to destination: Int) {
        let moved = offsets.map { proxies[$0] }
        let before = proxies.indices.prefix(destination).filter { !offsets.contains($0) }.map { proxies[$0] }
        let after = proxies.indices.dropFirst(destination).filter { !offsets.contains($0) }.map { proxies[$0] }
        change(\.githubProxies, \.githubProxies, before + moved + after)
    }

    public var hasUsualProxies: Bool { proxies == EngineSettings.usualProxies }

    public func restoreProxies() {
        change(\.githubProxies, \.githubProxies, EngineSettings.usualProxies)
    }

    /// Call when the user has finished typing or used the switch.
    public func applyLimits() {
        limit.tidy()
        uploadLimit.tidy()
        if let value = limit.value, value != values.speedLimit { change(\.speedLimit, \.speedLimit, value) }
        if let value = uploadLimit.value, value != values.uploadLimit { change(\.uploadLimit, \.uploadLimit, value) }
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
        guard !unsent.isEmpty else { return }
        let change = unsent
        unsent = SettingsChange()
        requests += 1
        do {
            saved = try await engine.updateSettings(change)
        } catch {
            self.error = error.message
        }
        requests -= 1
        follow(saved)
    }

    private func change<Value: Equatable>(
        _ shown: WritableKeyPath<EngineSettings, Value>, _ sent: WritableKeyPath<SettingsChange, Value?>,
        _ value: Value
    ) {
        guard values[keyPath: shown] != value else { return }
        values[keyPath: shown] = value
        unsent[keyPath: sent] = value
        timer?.cancel()
        timer = Task { [weak self] in
            try? await Task.sleep(for: Self.settlingTime)
            if !Task.isCancelled { await self?.flush() }
        }
    }

    private func show(_ settings: EngineSettings) {
        if settings.speedLimit != values.speedLimit { limit = SpeedLimitField(settings.speedLimit) }
        if settings.uploadLimit != values.uploadLimit { uploadLimit = SpeedLimitField(settings.uploadLimit) }
        if settings != values { values = settings }
    }
}
