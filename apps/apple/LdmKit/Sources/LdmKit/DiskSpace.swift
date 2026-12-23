import Foundation

/// A drive that is too small for the queue.
public struct Shortage: Sendable, Equatable {
    /// Drives are never filled to the last byte.
    static let reserve: UInt64 = 50_000_000

    public let folder: String
    public let missing: UInt64

    public var description: String {
        let name = FileManager.default.displayName(atPath: folder)
        return "The queue needs \(Format.size(missing)) more than there is in “\(name)”"
    }

    struct Drive: Hashable {
        var id: String
        var free: UInt64
    }

    /// What downloads that will run without anyone's doing still have to write, by folder.
    static func needs(of downloads: some Sequence<Download>) -> [String: UInt64] {
        downloads.reduce(into: [:]) { needs, download in
            guard download.state.isActive || download.state == .queued, let missing = download.missing else { return }
            needs[download.directory, default: 0] += missing
        }
    }

    /// Of all drives the one that lacks most. Folders on the same drive share its space.
    static func worst(_ needs: [String: UInt64], drive: (String) -> Drive?) -> Shortage? {
        var drives: [String: (free: UInt64, folder: String, needed: UInt64)] = [:]
        for (folder, needed) in needs.sorted(by: { $0.key < $1.key }) {
            guard let drive = drive(folder) else { continue }
            drives[drive.id, default: (drive.free, folder, 0)].needed += needed
        }
        return drives.values
            .filter { $0.needed > 0 && $0.needed + reserve > $0.free }
            .map { Shortage(folder: $0.folder, missing: $0.needed + reserve - $0.free) }
            .max { $0.missing < $1.missing }
    }

    /// Asks the drive, which can take a moment.
    @Sendable static func drive(of folder: String) -> Drive? {
        // The folder itself may not exist yet.
        var url = URL(filePath: folder, directoryHint: .isDirectory)
        while !FileManager.default.fileExists(atPath: url.path), url.path != "/" { url.deleteLastPathComponent() }
        guard let values = try? FileManager.default.attributesOfFileSystem(forPath: url.path),
            let id = values[.systemNumber] as? NSNumber, let free = values[.systemFreeSize] as? NSNumber
        else { return nil }
        var space = free.uint64Value
        #if canImport(Darwin)
            // The system deletes what it can do without when a file needs the space.
            let key = URLResourceKey.volumeAvailableCapacityForImportantUsageKey
            let capacity = try? url.resourceValues(forKeys: [key]).volumeAvailableCapacityForImportantUsage
            if let capacity, capacity > 0 { space = max(space, UInt64(capacity)) }
        #endif
        return Drive(id: id.stringValue, free: space)
    }
}
