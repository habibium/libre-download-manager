import Foundation

/// Makes `ldm` a command in the terminal through a link to the program inside the app.
public struct CommandLineTool: Sendable {
    public enum Status: Sendable, Equatable {
        case missing
        case installed(URL)
        /// Something else has this name, which stays as it is.
        case taken(URL)
    }

    private let tool: URL
    private let directories: [URL]

    /// The first directory is on everybody's search path but often belongs to the administrator.
    public init(
        tool: URL,
        directories: [URL] = [
            URL(filePath: "/usr/local/bin"), .homeDirectory.appending(path: ".local/bin"),
        ]
    ) {
        self.tool = tool
        self.directories = directories
    }

    public var status: Status {
        var taken: URL?
        for link in links {
            switch target(of: link) {
            case .some(let target) where isOurs(target): return .installed(link)
            case .none where !exists(link): break
            default: taken = taken ?? link
            }
        }
        return taken.map(Status.taken) ?? .missing
    }

    /// Where the link would go: the first place that can be written without extra rights.
    public var destination: URL? {
        directories.first(where: isUsable)?.appending(path: "ldm")
    }

    /// Whether every terminal finds `link` without further settings.
    public static func isOnSearchPath(_ link: URL) -> Bool {
        link.deletingLastPathComponent().path == "/usr/local/bin"
    }

    public func install() throws {
        guard status == .missing, let destination else { return }
        let files = FileManager.default
        try files.createDirectory(at: destination.deletingLastPathComponent(), withIntermediateDirectories: true)
        try files.createSymbolicLink(at: destination, withDestinationURL: tool)
    }

    public func remove() throws {
        for link in links {
            if let target = target(of: link), isOurs(target) { try FileManager.default.removeItem(at: link) }
        }
    }

    /// Follows the app after it was moved.
    public func repair() throws {
        for link in links {
            guard let target = target(of: link), isOurs(target), target != tool.path else { continue }
            try FileManager.default.removeItem(at: link)
            try FileManager.default.createSymbolicLink(at: link, withDestinationURL: tool)
        }
    }

    private var links: [URL] { directories.map { $0.appending(path: "ldm") } }

    private func target(of link: URL) -> String? {
        try? FileManager.default.destinationOfSymbolicLink(atPath: link.path)
    }

    private func isOurs(_ target: String) -> Bool {
        target == tool.path || target.hasSuffix(".app/Contents/MacOS/ldm")
    }

    /// Also sees links whose target is gone.
    private func exists(_ url: URL) -> Bool {
        (try? FileManager.default.attributesOfItem(atPath: url.path)) != nil
    }

    private func isUsable(_ directory: URL) -> Bool {
        let files = FileManager.default
        if files.fileExists(atPath: directory.path) { return files.isWritableFile(atPath: directory.path) }
        // Only the user's own folder may be created.
        return directory.path.hasPrefix(URL.homeDirectory.path + "/")
    }
}
