import Foundation

/// Finds links in text from the clipboard, a drop, a share or the add dialog.
public enum Links {
    public static func isLink(_ text: some StringProtocol) -> Bool {
        isMagnet(text) || has(["http", "https", "ftp", "ftps"], text)
    }

    /// What a browser can open.
    public static func isWebLink(_ text: some StringProtocol) -> Bool {
        has(["http", "https"], text)
    }

    private static func has(_ schemes: Set<String>, _ text: some StringProtocol) -> Bool {
        guard let separator = text.range(of: "://") else { return false }
        let host = text[separator.upperBound...].prefix { !"/?#".contains($0) }
        return schemes.contains(text[..<separator.lowerBound].lowercased()) && !host.isEmpty && !hasGaps(text)
    }

    public static func isMagnet(_ text: some StringProtocol) -> Bool {
        let lower = text.lowercased()
        guard lower.hasPrefix("magnet:?"), !hasGaps(text) else { return false }
        return lower.dropFirst("magnet:?".count).split(separator: "&").contains {
            $0.hasPrefix("xt=urn:bt") && $0.count > "xt=urn:btih:".count
        }
    }

    /// Whether it leads to a torrent, as far as the link itself tells.
    public static func isTorrent(_ text: some StringProtocol) -> Bool {
        isMagnet(text) || isWebLink(text) && address(text).lowercased().hasSuffix(ending)
    }

    /// The name that a link to a torrent gives it.
    public static func torrentName(_ link: String) -> String? {
        var name: String?
        if isMagnet(link) {
            let query = link.split(separator: "?", maxSplits: 1).last ?? ""
            let value = query.split(separator: "&").first { $0.hasPrefix("dn=") }?.dropFirst("dn=".count)
            name = value.map { $0.replacing("+", with: " ") }.map(String.init)
        } else {
            name = address(link).split(separator: "/").last.map { String($0.dropLast(ending.count)) }
        }
        let decoded = name?.removingPercentEncoding ?? ""
        return decoded.allSatisfy(\.isWhitespace) ? nil : decoded
    }

    private static let ending = ".torrent"

    private static func address(_ link: some StringProtocol) -> String {
        String(link.prefix { !"?#".contains($0) })
    }

    private static func hasGaps(_ text: some StringProtocol) -> Bool {
        text.unicodeScalars.contains { $0.properties.isWhitespace || $0.properties.generalCategory == .control }
    }

    /// For the eyes only: "ftp://ada:•••@files.example.org/a".
    public static func withoutPassword(_ link: String) -> String {
        guard let separator = link.range(of: "://") else { return link }
        let rest = link[separator.upperBound...]
        let end = rest.firstIndex { "/?#".contains($0) } ?? rest.endIndex
        guard let at = rest[..<end].lastIndex(of: "@"), let colon = rest[..<at].firstIndex(of: ":"),
            rest.index(after: colon) < at
        else { return link }
        return "\(link[...colon])•••\(link[at...])"
    }

    /// Every link in `text`, without duplicates.
    public static func find(in text: String) -> [String] {
        unique(text.split { $0.isWhitespace }.filter { isLink($0) }.map(String.init))
    }

    /// The links if `text` consists of nothing else, so that prose which merely mentions a link is
    /// left alone.
    public static func only(in text: String) -> [String]? {
        let lines = lines(of: text)
        return !lines.isEmpty && lines.allSatisfy { isLink($0) } ? lines : nil
    }

    /// What the user typed, one entry per line. Not checked: the engine decides what it accepts and
    /// explains why not.
    public static func lines(of text: String) -> [String] {
        unique(
            text.split(whereSeparator: \.isNewline)
                .map { $0.trimmingCharacters(in: .whitespaces) }
                .filter { !$0.isEmpty })
    }

    /// What can be said about a line before the engine has read it.
    static func guess(_ line: String) -> FoundLink {
        FoundLink(url: line, kind: isTorrent(line) ? .torrent : .file)
    }

    /// The site in a link, such as "example.org".
    public static func host(of link: String) -> String? {
        URLComponents(string: link)?.host.flatMap { $0.isEmpty ? nil : $0 }
    }

    static func unique(_ items: [String]) -> [String] {
        var seen = Set<String>()
        return items.filter { seen.insert($0).inserted }
    }
}

/// What somebody wants to add.
public struct Offer: Sendable, Equatable, Codable {
    public var links: [String]
    public var torrents: [TorrentData]
    /// The links are pages on which to look for a video.
    public var areVideos: Bool?

    public init(links: [String] = [], torrents: [TorrentData] = [], areVideos: Bool? = nil) {
        self.links = links
        self.torrents = torrents
        self.areVideos = areVideos
    }

    public var isEmpty: Bool { links.isEmpty && torrents.isEmpty }

    /// From links and files that the system passes on. Throws what is wrong with a file.
    public init(urls: [URL]) throws(EngineError) {
        self.init()
        for url in urls {
            if url.isFileURL {
                torrents.append(try TorrentData(contentsOf: url))
            } else if Links.isLink(url.absoluteString) {
                links.append(url.absoluteString)
            }
        }
    }

    public mutating func append(_ other: Offer) {
        links = Links.unique(links + other.links)
        torrents += other.torrents.filter { !torrents.contains($0) }
        areVideos = areVideos ?? other.areVideos
    }
}

/// A torrent file in the form that the engine takes.
public struct TorrentData: Sendable, Equatable, Codable {
    /// A message to the engine must not be longer than 16 MiB, and Base64 makes it a third larger.
    static let largest = 11 << 20

    /// Without the ending.
    public var name: String
    public var base64: String

    public init(contentsOf file: URL) throws(EngineError) {
        // Files from other apps on the phone are out of reach without this.
        let isScoped = file.startAccessing()
        defer { if isScoped { file.stopAccessing() } }
        let content: Data
        do {
            content = try Data(contentsOf: file, options: .mappedIfSafe)
        } catch {
            throw EngineError("Cannot read “\(file.lastPathComponent)”: \(error.localizedDescription)")
        }
        guard content.count <= Self.largest else {
            throw EngineError("“\(file.lastPathComponent)” is too large for a torrent file")
        }
        // Every torrent file is a dictionary in this encoding.
        guard content.first == UInt8(ascii: "d") else {
            throw EngineError("“\(file.lastPathComponent)” is not a torrent file")
        }
        name = file.deletingPathExtension().lastPathComponent
        base64 = content.base64EncodedString()
    }
}

extension URL {
    fileprivate func startAccessing() -> Bool {
        #if canImport(Darwin)
            startAccessingSecurityScopedResource()
        #else
            false
        #endif
    }

    fileprivate func stopAccessing() {
        #if canImport(Darwin)
            stopAccessingSecurityScopedResource()
        #endif
    }
}
