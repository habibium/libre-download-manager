import Foundation

/// Where the engine keeps its socket and state. Must agree with `ldm_ipc::Paths`.
public struct EnginePaths: Sendable, Equatable {
    public var socket: String
    /// Holds cookies of unfinished downloads: must stay private to the user.
    public var stateDirectory: String
    /// Set apart by `LDM_STATE_DIR`, as tests do.
    public var isIsolated: Bool

    public init(environment: [String: String] = ProcessInfo.processInfo.environment) {
        func path(_ variable: String) -> String? {
            environment[variable].flatMap { $0.hasPrefix("/") ? $0 : nil }
        }
        let home = path("HOME") ?? NSHomeDirectory()
        let chosen = path("LDM_STATE_DIR")
        stateDirectory = chosen ?? home + "/Library/Application Support/libre-download-manager"
        socket = path("LDM_SOCKET") ?? stateDirectory + "/engine.sock"
        isIsolated = chosen != nil
    }

    public var log: String { stateDirectory + "/engine.log" }

    /// `LDM_DAEMON`, or `ldmd` next to `executable`.
    public static func daemon(
        environment: [String: String] = ProcessInfo.processInfo.environment,
        executable: URL? = Bundle.main.executableURL
    ) -> URL {
        if let path = environment["LDM_DAEMON"], path.hasPrefix("/") { return URL(filePath: path) }
        let directory = executable?.resolvingSymlinksInPath().deletingLastPathComponent()
        return (directory ?? URL(filePath: "/usr/local/bin")).appending(path: "ldmd")
    }
}
