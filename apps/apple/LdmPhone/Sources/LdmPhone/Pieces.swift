import Foundation

/// A part of a file for the system to fetch while the app is suspended.
public struct PieceOrder: Sendable {
    public var download: UInt64
    public var url: String
    /// Everything the request needs, including `Range`.
    public var headers: [(String, String)]
    public var length: UInt64

    /// If the file has changed, `If-Range` brings all of it, once for every piece, and nobody can
    /// stop that while the app is suspended. These headers ask for a refusal instead.
    static func header(_ name: String, _ value: String) -> (String, String) {
        if name.caseInsensitiveCompare("If-Range") != .orderedSame { return (name, value) }
        return (value.hasPrefix("\"") ? "If-Match" : "If-Unmodified-Since", value)
    }
}

/// The complete answer to the request for a piece.
public struct FinishedPiece: Codable, Sendable {
    public var download: UInt64
    public var status: Int
    public var headers: [String: String]
    /// Only a name in the folder of the inbox, because the system moves that folder.
    var name: String
    var folder: URL?

    public var file: URL { (folder ?? URL(filePath: "/")).appending(path: name) }

    enum CodingKeys: String, CodingKey {
        case download, status, headers, name
    }
}

/// Keeps finished pieces until the engine takes them. They may arrive while the app is being woken,
/// and it may be ended again before it gets around to them.
public struct PieceInbox: Sendable {
    private let folder: URL

    public init(folder: URL) {
        self.folder = folder
    }

    /// Moves `file` here. It is lost if this fails, and the engine fetches it itself.
    func store(_ file: URL, of download: UInt64, status: Int, headers: [String: String]) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let name = UUID().uuidString
        try FileManager.default.moveItem(at: file, to: folder.appending(path: name))
        // The engine has no use for them, and nothing else should keep them.
        let headers = headers.filter { $0.key.caseInsensitiveCompare("Set-Cookie") != .orderedSame }
        let piece = FinishedPiece(download: download, status: status, headers: headers, name: name)
        // Written last: a piece without a description does not count.
        try JSONEncoder().encode(piece).write(to: description(of: name), options: .atomic)
    }

    func pieces() -> [FinishedPiece] {
        let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        return files.filter { $0.pathExtension == "json" }.compactMap { file in
            guard var piece = try? JSONDecoder().decode(FinishedPiece.self, from: Data(contentsOf: file)) else {
                return nil
            }
            piece.folder = folder
            return piece
        }
    }

    func remove(_ piece: FinishedPiece) {
        try? FileManager.default.removeItem(at: description(of: piece.name))
        try? FileManager.default.removeItem(at: folder.appending(path: piece.name))
    }

    /// Whatever is left when all pieces were taken belongs to none.
    func clear() {
        try? FileManager.default.removeItem(at: folder)
    }

    private func description(of name: String) -> URL {
        folder.appending(path: name + ".json")
    }
}
