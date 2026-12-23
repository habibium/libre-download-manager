import Foundation

/// A published checksum in whatever form it was copied.
public struct Checksum: Sendable, Equatable {
    /// "SHA-256"
    public var kind: String
    /// As the engine wants it, such as `sha256:9f86d0…`.
    public var value: String

    private static let kinds = [
        ("md5", "MD5", 32), ("sha1", "SHA-1", 40), ("sha256", "SHA-256", 64), ("sha512", "SHA-512", 128),
    ]

    /// `nil` if there is nothing yet. An error says what is wrong.
    public static func read(_ text: String) throws(EngineError) -> Checksum? {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty { return nil }
        let named = namedKind(text)
        // The longest, because file names next to a checksum may look like short ones.
        let digits = text.split { !($0.isASCII && $0.isHexDigit) }.max { $0.count < $1.count } ?? ""
        if let (prefix, kind, _) = kinds.first(where: { $0.2 == digits.count }) {
            guard named == nil || named == prefix else { throw EngineError("This is as long as \(kind)") }
            return Checksum(kind: kind, value: "\(prefix):\(digits.lowercased())")
        }
        if let named, let checksum = fromBase64(text, named) { return checksum }
        if digits.count == 96, named == nil || named == "sha512" { throw EngineError("SHA-384 cannot be checked") }
        let closest = kinds.first { $0.0 == named } ?? kinds.first { $0.2 > digits.count }
        guard let (_, kind, length) = closest, digits.count >= 8, digits.count * 2 > text.count else {
            throw EngineError("Not a checksum")
        }
        throw EngineError("\(digits.count) of the \(length) characters of \(kind)")
    }

    /// "sha256:…", "SHA-256 (file.iso) = …", "sha256-…"
    private static func namedKind(_ text: String) -> String? {
        let start = String(text.lowercased().filter { !"-_ ".contains($0) }.prefix(6))
        return kinds.map(\.0).filter { start.hasPrefix($0) }.max { $0.count < $1.count }
    }

    /// As on websites that use subresource integrity.
    private static func fromBase64(_ text: String, _ prefix: String) -> Checksum? {
        guard let start = text.firstIndex(where: { "-:=".contains($0) }) else { return nil }
        let encoded = text[text.index(after: start)...].trimmingCharacters(in: .whitespaces)
        guard let bytes = Data(base64Encoded: encoded),
            let (_, kind, _) = kinds.first(where: { $0.0 == prefix && $0.2 == bytes.count * 2 })
        else { return nil }
        return Checksum(kind: kind, value: prefix + ":" + bytes.map { String(format: "%02x", $0) }.joined())
    }

    /// Splits what the engine reports into kind and digits.
    public static func display(_ value: String) -> (kind: String, digits: String) {
        guard let separator = value.firstIndex(of: ":") else { return ("Checksum", value) }
        let prefix = String(value[..<separator])
        let kind = kinds.first { $0.0 == prefix }?.1 ?? prefix
        return (kind, String(value[value.index(after: separator)...]))
    }
}
