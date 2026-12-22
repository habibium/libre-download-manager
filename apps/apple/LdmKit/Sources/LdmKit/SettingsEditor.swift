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
    }

    public func setDownloadDirectory(_ path: String) {
        values.downloadDirectory = path
        change { $0.downloadDirectory = path }
    }

    public func setConnections(_ number: Int) {
        values.connections = number
        change { $0.connections = number }
    }

    public func setMaxConcurrent(_ number: Int) {
        values.maxConcurrent = number
        change { $0.maxConcurrent = number }
    }

    public func setMaxRetries(_ number: Int) {
        values.maxRetries = number
        change { $0.maxRetries = number }
    }

    /// Call when the user has finished typing or used the switch.
    public func applyLimit() {
        limit.tidy()
        guard let value = limit.value, value != values.speedLimit else { return }
        values.speedLimit = value
        change { $0.speedLimit = value }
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

    private func change(_ edit: (inout SettingsChange) -> Void) {
        edit(&unsent)
        timer?.cancel()
        timer = Task { [weak self] in
            try? await Task.sleep(for: Self.settlingTime)
            if !Task.isCancelled { await self?.flush() }
        }
    }

    private func show(_ settings: EngineSettings) {
        if settings.speedLimit != values.speedLimit { limit = SpeedLimitField(settings.speedLimit) }
        if settings != values { values = settings }
    }
}
