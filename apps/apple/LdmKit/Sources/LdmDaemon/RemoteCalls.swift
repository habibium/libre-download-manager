import Foundation
import LdmKit

/// Raised by the engine whenever a change would break an older app.
let protocolVersion = 3

/// The engine is older than the app.
private let methodNotFound = -32601

struct Nothing: Codable, Sendable {}

struct EngineInfo: Decodable, Sendable {
    var version: String
    var `protocol`: Int
    var pid: Int32
}

/// One connection for calls, which the engine answers in order.
final class CallConnection {
    private let socket: LineSocket
    private var lastID = 0

    init(path: String, timeout: TimeInterval?) throws(DaemonError) {
        socket = try LineSocket(path: path, timeout: timeout)
    }

    func call<Output: Decodable>(_ method: String, _ params: some Encodable) throws(DaemonError) -> Output {
        lastID += 1
        let request = Request(id: lastID, method: method, params: params)
        guard let message = try? JSONEncoder().encode(request) else { throw .misunderstood("invalid parameters") }
        try socket.send(message)
        let response: Response<Output> = try decode(socket.receive())
        if let error = response.error {
            throw .refused(error.forUser)
        }
        guard response.id == lastID, let result = response.result else {
            throw .misunderstood("the answer does not match the request")
        }
        return result
    }

    /// Turns the connection into a stream of notifications, starting with a snapshot.
    func subscribe() throws(DaemonError) -> LineSocket {
        let _: Nothing = try call("events.subscribe", Nothing())
        return socket
    }
}

private struct Request<Params: Encodable>: Encodable {
    var jsonrpc = "2.0"
    var id: Int
    var method: String
    var params: Params
}

private struct Response<Output: Decodable>: Decodable {
    struct Failure: Decodable {
        struct Data: Decodable {
            var id: DownloadID
        }

        var code: Int
        var message: String
        var data: Data?

        var forUser: EngineError {
            switch code {
            case methodNotFound: .isNotSupported
            case 5: EngineError(message, .known(data?.id))
            case 6: EngineError(message, .needsTools)
            case 7: EngineError(message, .noMedia)
            case 8: EngineError(message, .needsLogin)
            default: EngineError(message)
            }
        }
    }

    var id: Int?
    var result: Output?
    var error: Failure?
}

/// What the engine sends without being asked.
enum EngineNotification: Decodable, Sendable {
    case message(EngineMessage)
    /// Somebody stopped the engine on purpose.
    case shutdown
    /// From a newer engine.
    case unknown

    private enum Keys: String, CodingKey {
        case method, params, type, data, downloads, settings, status
    }

    init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: Keys.self)
        switch try values.decode(String.self, forKey: .method) {
        case "snapshot":
            let snapshot = try values.nestedContainer(keyedBy: Keys.self, forKey: .params)
            self = .message(
                .snapshot(
                    try snapshot.decode([Download].self, forKey: .downloads),
                    try snapshot.decode(EngineSettings.self, forKey: .settings),
                    try snapshot.decodeIfPresent(EngineStatus.self, forKey: .status) ?? EngineStatus()))
        case "event":
            let event = try values.nestedContainer(keyedBy: Keys.self, forKey: .params)
            switch try event.decode(String.self, forKey: .type) {
            case "added": self = .message(.added(try event.decode(Download.self, forKey: .data)))
            case "updated": self = .message(.updated(try event.decode(Download.self, forKey: .data)))
            case "removed": self = .message(.removed(try event.decode(DownloadID.self, forKey: .data)))
            case "settings": self = .message(.settings(try event.decode(EngineSettings.self, forKey: .data)))
            case "status": self = .message(.status(try event.decode(EngineStatus.self, forKey: .data)))
            default: self = .unknown
            }
        case "shutdown":
            self = .shutdown
        default:
            self = .unknown
        }
    }
}

func decode<Value: Decodable>(_ data: Data) throws(DaemonError) -> Value {
    do {
        return try JSONDecoder().decode(Value.self, from: data)
    } catch {
        // The details could quote what was sent, so they stay out of the message.
        throw .misunderstood("it cannot be read")
    }
}
