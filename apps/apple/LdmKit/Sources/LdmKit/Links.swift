import Foundation

/// Finds web links in text from the clipboard, a drop, a share or the add dialog.
public enum Links {
    public static func isLink(_ text: some StringProtocol) -> Bool {
        guard let separator = text.range(of: "://") else { return false }
        let scheme = text[..<separator.lowerBound].lowercased()
        let host = text[separator.upperBound...].prefix { !"/?#".contains($0) }
        return (scheme == "http" || scheme == "https") && !host.isEmpty
            && !text.unicodeScalars.contains { $0.properties.isWhitespace || $0.properties.generalCategory == .control }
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

    static func unique(_ items: [String]) -> [String] {
        var seen = Set<String>()
        return items.filter { seen.insert($0).inserted }
    }
}
