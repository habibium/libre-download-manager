import Foundation

/// Connects to the engine, starting it first if necessary.
struct Launcher: Sendable {
    static let startTimeout: TimeInterval = 10
    static let startPoll: TimeInterval = 0.02
    static let restartPause: TimeInterval = 0.3

    var paths: EnginePaths
    var daemon: URL

    func connectOrStart() throws(DaemonError) -> CallConnection {
        do {
            return try CallConnection(path: paths.socket, timeout: nil)
        } catch .system(ENAMETOOLONG) {
            // No engine can change that.
            throw .system(ENAMETOOLONG)
        } catch {}

        let deadline = Date.now + Self.startTimeout
        var child = try start()
        while true {
            Thread.sleep(forTimeInterval: Self.startPoll)
            if let connection = try? CallConnection(path: paths.socket, timeout: nil) {
                // Another client was faster. Our engine would wait for the lock and take over as
                // soon as the user stops the other one.
                let info: EngineInfo? = try? connection.call("engine.info", Nothing())
                if let info, info.pid != child.id { child.terminate() }
                return connection
            }
            if Date.now >= deadline {
                child.terminate()
                throw .cannotStart(reason())
            }
            // The previous engine may still be shutting down and hold the lock.
            if !child.isRunning {
                Thread.sleep(forTimeInterval: Self.restartPause)
                child = try start()
            }
        }
    }

    private func start() throws(DaemonError) -> DetachedProcess {
        do {
            try FileManager.default.createDirectory(
                atPath: paths.stateDirectory, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        } catch {
            throw .cannotStart(error.localizedDescription)
        }
        let environment = ProcessInfo.processInfo.environment.merging([
            "LDM_STATE_DIR": paths.stateDirectory,
            "LDM_SOCKET": paths.socket,
        ]) { $1 }
        return try DetachedProcess(
            daemon, arguments: paths.isIsolated ? ["--detach"] : ["--detach", "--notify"],
            environment: environment, log: paths.log)
    }

    /// The last thing the engine said before it gave up.
    private func reason() -> String {
        let log = (try? String(contentsOfFile: paths.log, encoding: .utf8)) ?? ""
        let last = log.split(whereSeparator: \.isNewline).last { !$0.allSatisfy(\.isWhitespace) }
        guard let last else { return "no answer within \(Int(Self.startTimeout)) s" }
        return last.hasPrefix("ldmd: ") ? String(last.dropFirst(6)) : String(last)
    }
}
