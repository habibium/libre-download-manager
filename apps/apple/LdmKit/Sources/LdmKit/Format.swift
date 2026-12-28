import Foundation

/// Sizes, speeds and durations as the engine writes them: decimal units, a point, and spaces that
/// keep a number and its unit on one line.
public enum Format {
    private static let units = ["B", "kB", "MB", "GB", "TB", "PB"]
    static let space = "\u{a0}"

    public static func size(_ bytes: UInt64) -> String {
        var value = Double(bytes)
        var unit = 0
        // 999.95 would round up to "1000.0".
        while value >= 999.95, unit < units.count - 1 {
            value /= 1000
            unit += 1
        }
        let number = unit == 0 ? "\(bytes)" : String(format: "%.1f", value)
        return number + space + units[unit]
    }

    public static func speed(_ bytesPerSecond: UInt64) -> String {
        size(bytesPerSecond) + "/s"
    }

    /// "2 MB", where nobody needs "2.0 MB": on an axis, or for what is only estimated.
    public static func roundSize(_ bytes: UInt64) -> String {
        size(bytes).replacing(".0" + space, with: space)
    }

    public static func duration(_ seconds: UInt64) -> String {
        let (days, hours) = (seconds / 86_400, seconds / 3600 % 24)
        let (minutes, rest) = (seconds / 60 % 60, seconds % 60)
        let text =
            switch (days, hours, minutes) {
            case (0, 0, 0): "\(rest) s"
            case (0, 0, _): minutes >= 10 || rest == 0 ? "\(minutes) min" : "\(minutes) min \(rest) s"
            case (0, _, 0): "\(hours) h"
            case (0, _, _): "\(hours) h \(minutes) min"
            case (_, 0, _): "\(days) d"
            default: "\(days) d \(hours) h"
            }
        return text.replacing(" ", with: space)
    }

    /// Never "0 %" for something or "100 %" for less than everything.
    public static func percent(_ fraction: Double) -> String {
        let percent = fraction * 100
        return percent > 0 && percent < 1 ? "under 1\(space)%" : "\(Int(percent))\(space)%"
    }

    /// "3 files", "1 file"
    static func count(_ number: Int, _ one: String, _ many: String) -> String {
        "\(number)\(space)\(number == 1 ? one : many)"
    }

    /// "yt-dlp, FFmpeg and QuickJS"
    static func list(_ names: [String]) -> String {
        names.count < 2 ? names.joined() : names.dropLast().joined(separator: ", ") + " and " + names.last!
    }

    /// "Joins picture and sound"
    static func sentence(_ text: String) -> String {
        text.prefix(1).uppercased() + text.dropFirst()
    }

    /// Seconds of a video as players write them: "10:35", "1:02:07"
    public static func playingTime(_ seconds: UInt64) -> String {
        let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60)
        return hours > 0
            ? String(format: "%d:%02d:%02d", Int(hours), Int(minutes), Int(rest))
            : String(format: "%d:%02d", Int(minutes), Int(rest))
    }

    /// The time alone if it can only be the next one, otherwise with the day.
    public static func moment(_ date: Date, now: Date = .now) -> String {
        let time = date.formatted(date: .omitted, time: .shortened)
        let distance = date.timeIntervalSince(now)
        if Calendar.current.isDate(date, inSameDayAs: now) || (0..<12 * 3600).contains(distance) { return time }
        if (0..<6 * 86_400).contains(distance) {
            return "\(date.formatted(.dateTime.weekday(.wide))), \(time)"
        }
        return date.formatted(date: .abbreviated, time: .shortened)
    }

    /// Keeps numbers and their units on one line: "220.0 MB", "26 %", "7 s left".
    static func unbreakable(_ text: String) -> String {
        let words = text.split(separator: " ", omittingEmptySubsequences: false)
        guard var result = words.first.map(String.init), words.count > 1 else { return text }
        for word in words.dropFirst() {
            let unit = word.hasSuffix("/s") ? word.dropLast(2) : word
            let isUnit = result.last?.isNumber == true && shortUnits.contains(String(unit))
            result += (isUnit || word == "left" ? space : " ") + word
        }
        return result
    }

    private static let shortUnits: Set = ["%", "B", "kB", "MB", "GB", "TB", "PB", "s", "min", "h", "d"]
}
