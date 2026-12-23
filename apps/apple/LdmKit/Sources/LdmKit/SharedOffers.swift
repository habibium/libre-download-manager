import Foundation

/// Links and torrents handed over by the share extension, which cannot start the app or its engine.
public struct SharedOffers: Sendable {
    private static let group = "group.io.github.habibium.LibreDownloadManager"

    private let folder: URL

    init(folder: URL) {
        self.folder = folder
    }

    /// `nil` if the app was signed without the folder that it shares with its extension.
    public init?() {
        #if canImport(Darwin)
            let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: Self.group)
            guard let container else { return nil }
            folder = container.appending(path: "offers", directoryHint: .isDirectory)
        #else
            return nil
        #endif
    }

    public func add(_ offer: Offer) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // The time keeps the order, and one file per call needs no locking between processes.
        let name = String(format: "%.6f", Date.now.timeIntervalSince1970) + "-" + UUID().uuidString
        try JSONEncoder().encode(offer).write(to: folder.appending(path: name), options: .atomic)
    }

    /// Returns everything and forgets it.
    public func take() -> Offer {
        let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        return files.sorted { $0.lastPathComponent < $1.lastPathComponent }.reduce(into: Offer()) { offer, file in
            defer { try? FileManager.default.removeItem(at: file) }
            if let more = try? JSONDecoder().decode(Offer.self, from: Data(contentsOf: file)) { offer.append(more) }
        }
    }
}
