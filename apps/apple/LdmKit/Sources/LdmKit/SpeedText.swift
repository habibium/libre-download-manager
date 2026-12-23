import Foundation

/// Speeds as the engine writes them: decimal units and a point, "1.5 MB/s".
public enum SpeedText {
    public static let range: ClosedRange<UInt64> = 1_000...10_000_000_000
    public static let suggestion: UInt64 = 1_000_000

    public static func format(_ bytesPerSecond: UInt64) -> String {
        Format.speed(bytesPerSecond)
    }

    /// Accepts "500k", "1.5 MB/s", "2,5". A number without a unit takes the unit of `current`.
    /// Too low and too high speeds become the lowest and highest possible.
    public static func parse(_ text: String, current: UInt64 = suggestion) -> UInt64? {
        var text = text.replacing(Format.space, with: " ").trimmingCharacters(in: .whitespaces).lowercased()
        text = text.replacing(",", with: ".")
        if text.last?.isNumber == true {
            text += format(current).lowercased().drop { !$0.isLetter }
        }
        if text.hasSuffix("/s") {
            text.removeLast(2)
        }
        let digits = text.prefix { $0.isASCII && $0.isNumber || $0 == "." }
        guard let number = Double(digits), let factor = factor(of: text.dropFirst(digits.count)) else { return nil }
        let value = min(number * factor, Double(range.upperBound))
        return max(UInt64(value.rounded()), range.lowerBound)
    }

    private static func factor(of unit: Substring) -> Double? {
        switch unit.trimmingCharacters(in: .whitespaces) {
        case "", "b": 1
        case "k", "kb": 1e3
        case "m", "mb": 1e6
        case "g", "gb": 1e9
        case "kib": 1024
        case "mib": 1024 * 1024
        case "gib": 1024 * 1024 * 1024
        default: nil
        }
    }
}
