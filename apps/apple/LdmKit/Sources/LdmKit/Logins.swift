import Foundation
import Observation

/// Names and passwords for sites that ask for them. The passwords stay in the engine.
@MainActor
@Observable
public final class Logins {
    /// `nil` until the engine has answered.
    public private(set) var all: [Login]?
    public var error: String?
    @ObservationIgnored private let engine: any Engine

    public init(engine: any Engine) {
        self.engine = engine
    }

    public func load() async {
        await update { engine throws(EngineError) in try await engine.logins() }
    }

    /// Replaces the one for the same site. Returns whether it worked.
    @discardableResult
    public func save(_ fields: LoginFields) async -> Bool {
        guard let host = fields.site, fields.isComplete else { return false }
        return await update { engine throws(EngineError) in
            try await engine.setLogin(
                host: host, username: fields.username.trimmingCharacters(in: .whitespaces), password: fields.password)
        }
    }

    public func remove(_ host: String) async {
        await update { engine throws(EngineError) in try await engine.removeLogin(host: host) }
    }

    @discardableResult
    private func update(_ call: (any Engine) async throws(EngineError) -> [Login]) async -> Bool {
        do throws(EngineError) {
            all = try await call(engine).sorted { $0.host < $1.host }
            return true
        } catch {
            self.error = error.message
            return false
        }
    }
}

/// A login while it is being entered.
public struct LoginFields: Sendable, Equatable, Identifiable {
    public let id = UUID()
    /// As somebody types or pastes it.
    public var host: String
    public var username: String
    public var password = ""
    /// To try again once the site is known.
    public var download: DownloadID?

    public init(host: String = "", username: String = "", download: DownloadID? = nil) {
        self.host = host
        self.username = username
        self.download = download
    }

    /// Without what an address has around it: "files.example.org", with a port if there is one.
    public var site: String? {
        let text = host.trimmingCharacters(in: .whitespaces)
        guard !text.isEmpty, !text.contains(where: \.isWhitespace),
            let url = URLComponents(string: text.contains("://") ? text : "https://" + text),
            let name = url.host?.lowercased(), !name.isEmpty
        else { return nil }
        return url.port.map { "\(name):\($0)" } ?? name
    }

    public var isComplete: Bool {
        site != nil && !username.trimmingCharacters(in: .whitespaces).isEmpty && !password.isEmpty
    }
}
