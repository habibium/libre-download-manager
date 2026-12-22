import Foundation
import Observation

/// What the add dialog holds and does.
@MainActor
@Observable
public final class AddForm: Identifiable {
    /// One link per line.
    public var text = "" {
        didSet { if text != oldValue { error = nil } }
    }
    /// Only offered for a single link.
    public var filename = ""
    /// `nil` leaves the choice to the settings.
    public var directory: String?
    public var connections: Int
    public var limit = SpeedLimitField()
    public var startsPaused = false
    public private(set) var error: String?
    public private(set) var isBusy = false

    public let defaults: EngineSettings
    @ObservationIgnored private let engine: any Engine
    @ObservationIgnored private var isAbandoned = false

    public init(engine: any Engine, settings: EngineSettings, links: [String]) {
        self.engine = engine
        defaults = settings
        connections = settings.connections
        text = links.joined(separator: "\n")
    }

    public var links: [String] { Links.lines(of: text) }
    public var takesFilename: Bool { links.count <= 1 }
    public var canSubmit: Bool { !isBusy && !links.isEmpty }
    public var shownDirectory: String { directory ?? defaults.downloadDirectory }

    /// Appends to what is already there.
    public func add(_ new: [String]) {
        text = Links.unique(links + new).joined(separator: "\n")
    }

    /// The links that are not added yet stay out.
    public func abandon() {
        isAbandoned = true
    }

    /// Returns whether everything was added, and what to show in the list. What failed stays in
    /// the form, with the reason in `error`.
    public func submit() async -> (isDone: Bool, newest: DownloadID?) {
        let links = links
        guard canSubmit else { return (false, nil) }
        guard let speedLimit = limit.value else {
            error = SpeedLimitField.complaint
            return (false, nil)
        }
        isBusy = true
        error = nil
        defer { isBusy = false }

        var failures: [(link: String, reason: String)] = []
        var newest: DownloadID?
        for link in links where !isAbandoned {
            do {
                newest = try await engine.add(request(for: link, isOnly: links.count == 1, speedLimit: speedLimit))
            } catch {
                failures.append((link, error.message))
            }
        }
        if failures.isEmpty { return (true, newest) }
        if failures.count < links.count { text = failures.map(\.link).joined(separator: "\n") }
        error = Self.describe(failures, of: links.count)
        return (false, newest)
    }

    private func request(for link: String, isOnly: Bool, speedLimit: UInt64) -> AddRequest {
        let name = filename.trimmingCharacters(in: .whitespaces)
        return AddRequest(
            url: link,
            directory: directory,
            filename: isOnly && !name.isEmpty ? name : nil,
            connections: connections == defaults.connections ? nil : connections,
            speedLimit: speedLimit,
            startPaused: startsPaused
        )
    }

    /// Names the links only if there is more than one it could be about.
    static func describe(_ failures: [(link: String, reason: String)], of total: Int) -> String {
        let shown = 3
        if total == 1 { return failures[0].reason }
        var lines = ["\(failures.count) of \(total) links could not be added:"]
        lines += failures.prefix(shown).map { "\($0.link): \($0.reason)" }
        if failures.count > shown { lines.append("… and \(failures.count - shown) more") }
        return lines.joined(separator: "\n")
    }
}

/// A switch and a text field that together set a speed limit.
public struct SpeedLimitField: Sendable, Equatable {
    public static let complaint = "Enter a speed such as “500 kB/s” or “2 MB/s”"

    public var isOn: Bool
    public var text: String
    /// What a number without a unit is measured by.
    private var known: UInt64

    /// `0` means unlimited.
    public init(_ limit: UInt64 = 0) {
        isOn = limit > 0
        known = limit > 0 ? limit : SpeedText.suggestion
        text = SpeedText.format(known)
    }

    /// Bytes per second, `0` for unlimited, or `nil` if the text makes no sense.
    public var value: UInt64? {
        isOn ? SpeedText.parse(text, current: known) : 0
    }

    /// Writes the understood speed back, or the last one that was.
    public mutating func tidy() {
        known = SpeedText.parse(text, current: known) ?? known
        text = SpeedText.format(known)
    }
}
