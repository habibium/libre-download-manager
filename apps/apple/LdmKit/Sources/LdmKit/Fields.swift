import Foundation

/// A proxy in the parts that people know.
public struct ProxyFields: Sendable, Equatable {
    private static let schemes = ["http", "https", "socks5", "socks5h"]

    public var mode: ProxyMode
    /// Without name and password: "socks5://proxy.example.org:1080"
    public var address: String
    public var username: String
    public var password: String
    /// Separated by commas or spaces.
    public var bypass: String
    /// Everything in the network around this device is reached without the proxy.
    public var skipsLocalNetwork: Bool

    public init(_ settings: ProxySettings) {
        mode = settings.mode
        bypass = settings.bypass.filter { $0 != ProxySettings.local }.joined(separator: ", ")
        skipsLocalNetwork = settings.bypass.contains(ProxySettings.local)
        (address, username, password) = (settings.url, "", "")
        guard let scheme = settings.url.range(of: "://") else { return }
        let rest = settings.url[scheme.upperBound...]
        let end = rest.firstIndex { "/?#".contains($0) } ?? rest.endIndex
        guard let at = rest[..<end].lastIndex(of: "@") else { return }
        let parts = rest[..<at].split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false)
        func plain(_ part: Substring?) -> String { part.map { $0.removingPercentEncoding ?? String($0) } ?? "" }
        address = String(settings.url[..<scheme.upperBound] + rest[rest.index(after: at)...])
        username = plain(parts.first)
        password = plain(parts.count > 1 ? parts[1] : nil)
    }

    /// Throws what is missing. Without "://" the address is one of a usual proxy.
    public func settings() throws(EngineError) -> ProxySettings {
        let names =
            (skipsLocalNetwork ? [ProxySettings.local] : [])
            + bypass.split { ",; \n\t".contains($0) }.map(String.init).filter { $0 != ProxySettings.local }
        var settings = ProxySettings(mode: mode, url: "", bypass: names)
        var address = address.trimmingCharacters(in: .whitespaces)
        if address.isEmpty {
            // The engine keeps the last one while another way is chosen.
            if mode == .manual { throw Self.complaint }
            return settings
        }
        if !address.contains("://") { address = "http://" + address }
        guard let url = URLComponents(string: address), let scheme = url.scheme?.lowercased(),
            Self.schemes.contains(scheme), let host = url.host, !host.isEmpty
        else { throw Self.complaint }
        let start = address.range(of: "://")!.upperBound
        settings.url = address[..<start] + credentials + address[start...]
        return settings
    }

    private static let complaint = EngineError(
        "Enter the address of a proxy, such as “socks5://proxy.example.org:1080”")

    private var credentials: String {
        // Everything else could end the name or the password too early.
        let safe = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-._~"))
        func encoded(_ text: String) -> String { text.addingPercentEncoding(withAllowedCharacters: safe) ?? "" }
        if username.isEmpty { return "" }
        return encoded(username) + (password.isEmpty ? "" : ":" + encoded(password)) + "@"
    }
}

/// A program and its arguments as one would type them in a terminal, but without a shell in between.
public struct CommandFields: Sendable, Equatable {
    /// Stands for the finished file.
    public static let file = "{file}"

    public var isOn: Bool
    public var program: String
    public var arguments: String

    public init(_ words: [String]) {
        isOn = !words.isEmpty
        program = words.first ?? ""
        arguments = words.isEmpty ? Self.file : words.dropFirst().map(Self.quoted).joined(separator: " ")
    }

    /// Empty while there is no program.
    public var words: [String] {
        let program = program.trimmingCharacters(in: .whitespaces)
        return isOn && !program.isEmpty ? [program] + Self.split(arguments) : []
    }

    /// An app of the Mac is started by the system, everything else directly.
    public mutating func use(_ file: URL) {
        if file.pathExtension.lowercased() == "app" {
            program = "/usr/bin/open"
            arguments = ["-a", file.path, Self.file].map(Self.quoted).joined(separator: " ")
        } else {
            program = file.path
            if arguments.isEmpty { arguments = Self.file }
        }
        isOn = true
    }

    static func quoted(_ word: String) -> String {
        let needsQuotes = word.isEmpty || word.contains { $0.isWhitespace || "\"'\\".contains($0) }
        return needsQuotes
            ? "\"" + word.replacing("\\", with: "\\\\").replacing("\"", with: "\\\"") + "\"" : word
    }

    /// Understands quotes and backslashes like a shell, and nothing else.
    static func split(_ text: String) -> [String] {
        var words: [String] = []
        var word: String?
        var quote: Character?
        var isEscaped = false
        for character in text {
            if isEscaped {
                // Within double quotes, a backslash only protects what would end or change them.
                if quote != nil, !"\"\\".contains(character) { word = (word ?? "") + "\\" }
                word = (word ?? "") + String(character)
                isEscaped = false
            } else if character == "\\", quote != "'" {
                isEscaped = true
            } else if let open = quote {
                if character == open { quote = nil } else { word = (word ?? "") + String(character) }
            } else if character == "\"" || character == "'" {
                quote = character
                word = word ?? ""
            } else if character.isWhitespace {
                if let finished = word { words.append(finished) }
                word = nil
            } else {
                word = (word ?? "") + String(character)
            }
        }
        if isEscaped { word = (word ?? "") + "\\" }
        if let word { words.append(word) }
        return words
    }
}

/// A category while it is being edited.
public struct CategoryFields: Sendable, Equatable, Identifiable {
    public let id: String
    public let isNew: Bool
    public var name: String
    public var folder: String
    /// "mp4 mkv webm"
    public var extensions: String

    public init(_ category: FileCategory) {
        id = category.id
        isNew = false
        name = category.name
        folder = category.folder
        extensions = category.extensions.joined(separator: " ")
    }

    public init() {
        id = "own-" + UUID().uuidString.prefix(8).lowercased()
        isNew = true
        (name, folder, extensions) = ("", "", "")
    }

    /// `nil` as long as something is missing. A folder that nobody has named gets the name of the category.
    public var category: FileCategory? {
        let name = name.trimmingCharacters(in: .whitespaces)
        let folder = folder.trimmingCharacters(in: .whitespaces)
        let endings = extensions.lowercased().split { ",; \n\t".contains($0) }
            .map { $0.trimmingCharacters(in: CharacterSet(charactersIn: ".*")) }
        let known = Links.unique(endings.filter { !$0.isEmpty })
        guard !name.isEmpty, !known.isEmpty else { return nil }
        return FileCategory(
            id: id, name: name, folder: folder.isEmpty ? Self.folder(for: name) : folder, extensions: known)
    }

    /// Without what would make it a path.
    static func folder(for name: String) -> String {
        let safe = name.map { "/\\:".contains($0) ? "-" : $0 }
        let folder = String(safe).trimmingCharacters(in: CharacterSet(charactersIn: ". "))
        return folder.isEmpty ? "Other" : folder
    }
}
