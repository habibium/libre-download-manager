import Dispatch
import Foundation
import LdmKit

/// Follows the engine's events on a thread of its own and connects again when they end.
final class Follower: @unchecked Sendable {
    static let firstRetry: TimeInterval = 0.5
    static let lastRetry: TimeInterval = 30
    /// A connection that lasted this long was healthy, so the pauses start over.
    static let healthy: TimeInterval = 10
    /// How often to look whether somebody else has started the engine again.
    static let returnPoll: TimeInterval = 3
    static let replacementTimeout: TimeInterval = 20
    /// When the app falls this far behind, the engine notices and sends a new snapshot.
    static let backlog = 256

    private let launcher: Launcher
    private let version: String?
    private let wake = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var isStopping = false
    /// Only touched on the thread.
    private var hasReplaced = false

    init(launcher: Launcher, version: String?) {
        self.launcher = launcher
        self.version = version
    }

    /// Set while the app itself stops the engine, so that it is not started again.
    var stopsDeliberately: Bool {
        get { lock.withLock { isStopping } }
        set { lock.withLock { isStopping = newValue } }
    }

    func retryNow() {
        stopsDeliberately = false
        wake.signal()
    }

    func start(_ receive: @escaping @MainActor @Sendable (EngineMessage) -> Void) {
        let slots = DispatchSemaphore(value: Self.backlog)
        let thread = Thread { [self] in
            follow { message in
                slots.wait()
                DispatchQueue.main.async {
                    MainActor.assumeIsolated { receive(message) }
                    slots.signal()
                }
            }
        }
        thread.name = "engine-events"
        thread.qualityOfService = .userInitiated
        thread.start()
    }

    private func follow(_ send: (EngineMessage) -> Void) {
        var delay = Self.firstRetry
        while true {
            let started = Date.now
            var error: DaemonError?
            do throws(DaemonError) {
                try forwardEvents(send)
            } catch let reason {
                error = reason
            }
            guard let error, !stopsDeliberately else {
                send(.stopped)
                waitForReturn()
                delay = Self.firstRetry
                continue
            }
            send(.lost(error.isGone ? "Reconnecting to the download engine…" : error.message))
            if Date.now.timeIntervalSince(started) > Self.healthy { delay = Self.firstRetry }
            switch wake.wait(timeout: .now() + delay) {
            case .success: delay = Self.firstRetry
            case .timedOut: delay = min(delay * 2, Self.lastRetry)
            }
        }
    }

    /// Returns when somebody has started the engine again, or the user wants it back.
    private func waitForReturn() {
        while wake.wait(timeout: .now() + Self.returnPoll) == .timedOut {
            if (try? CallConnection(path: launcher.paths.socket, timeout: nil)) != nil { return }
        }
    }

    /// Returns when the engine was stopped on purpose.
    private func forwardEvents(_ send: (EngineMessage) -> Void) throws(DaemonError) {
        var connection = try launcher.connectOrStart()
        var info: EngineInfo = try connection.call("engine.info", Nothing())
        if let version, info.version != version, !hasReplaced {
            // Once only: if it does not help, the app has to live with this engine.
            hasReplaced = true
            connection = try replace(connection)
            info = try connection.call("engine.info", Nothing())
        }
        guard info.protocol == protocolVersion else { throw .wrongVersion(info.version) }
        let events = try connection.subscribe()
        while true {
            let notification: EngineNotification = try decode(events.receive())
            switch notification {
            case .message(let message): send(message)
            case .shutdown: return
            case .unknown: break
            }
        }
    }

    /// The new engine continues the downloads of the old one.
    private func replace(_ old: CallConnection) throws(DaemonError) -> CallConnection {
        let _: Nothing? = try? old.call("engine.shutdown", Nothing())
        let deadline = Date.now + Self.replacementTimeout
        while (try? CallConnection(path: launcher.paths.socket, timeout: nil)) != nil, Date.now < deadline {
            Thread.sleep(forTimeInterval: Launcher.startPoll)
        }
        return try launcher.connectOrStart()
    }
}
