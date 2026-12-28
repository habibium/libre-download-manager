import Foundation
import LdmKit

enum DaemonError: Error, Equatable {
    case notRunning
    case hungUp
    case timedOut
    case system(Int32)
    case misunderstood(String)
    /// The engine refused the call; the message is fit for the user.
    case refused(EngineError)
    case cannotStart(String)
    case wrongVersion(String)

    init(errno code: Int32) {
        self =
            switch code {
            case ECONNREFUSED, ENOENT: .notRunning
            case EPIPE, ECONNRESET: .hungUp
            case EAGAIN, EWOULDBLOCK: .timedOut
            default: .system(code)
            }
    }

    /// The engine has ended, so a new one may answer.
    var isGone: Bool { self == .notRunning || self == .hungUp }

    var message: String {
        switch self {
        case .notRunning: "The download engine is not running"
        case .hungUp: "The download engine closed the connection"
        case .timedOut: "The download engine does not answer"
        case .system(let code): "Cannot talk to the download engine: \(String(cString: strerror(code)))"
        case .misunderstood(let details): "Unexpected answer from the download engine: \(details)"
        case .refused(let error): error.message.prefix(1).uppercased() + error.message.dropFirst()
        case .cannotStart(let details): "Cannot start the download engine: \(details)"
        case .wrongVersion(let version):
            """
            Version \(version) of the download engine is still running and does not match this app. \
            Choose “Quit and Stop Downloads” and open the app again
            """
        }
    }

    var forUser: EngineError {
        if case .refused(let error) = self { return EngineError(message, error.kind) }
        return EngineError(message)
    }
}
