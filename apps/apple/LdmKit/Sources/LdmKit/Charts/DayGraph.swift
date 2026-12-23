import Foundation

/// What was downloaded on each of the last 31 days, in the user's time zone.
public struct DayGraph: Sendable, Equatable {
    public struct Day: Sendable, Equatable, Identifiable {
        /// Its beginning.
        public let date: Date
        public var downloaded: UInt64 = 0
        public var uploaded: UInt64 = 0
        public var files = 0
        public var id: Date { date }
    }

    public static let length = 31

    /// The oldest day first, today last.
    public let days: [Day]
    public let scale: AxisScale
    private let calendar: Calendar

    public init(hours: [Traffic], now: Date = .now, calendar: Calendar = .current) {
        self.calendar = calendar
        let today = calendar.startOfDay(for: now)
        var days = (0..<Self.length).reversed().compactMap { ago in
            calendar.date(byAdding: .day, value: -ago, to: today).map { Day(date: calendar.startOfDay(for: $0)) }
        }
        let indexes = Dictionary(zip(days.map(\.date), days.indices)) { first, _ in first }
        for traffic in hours {
            let day = calendar.startOfDay(for: Date(timeIntervalSince1970: TimeInterval(traffic.hour)))
            // The clock may have been ahead for a while.
            guard let index = indexes[day] else { continue }
            days[index].downloaded += traffic.downloaded
            days[index].uploaded += traffic.uploaded
            days[index].files += traffic.files
        }
        self.days = days
        scale = AxisScale(upTo: days.map(\.downloaded).max() ?? 0)
    }

    public func downloaded(inLast count: Int) -> UInt64 {
        days.suffix(count).reduce(0) { $0 + $1.downloaded }
    }

    public var uploaded: UInt64 { days.reduce(0) { $0 + $1.uploaded } }

    /// Every seventh, counted from today, so that today always has one.
    public var labelledDates: [Date] {
        days.indices.reversed().filter { (days.count - 1 - $0) % 7 == 0 }.map { days[$0].date }
    }

    public func name(of date: Date) -> String {
        date.formatted(style.weekday(.wide).day().month(.wide))
    }

    /// "9 Dec", or "Today".
    public func shortName(of date: Date) -> String {
        date == days.last?.date ? "Today" : date.formatted(style.day().month(.abbreviated))
    }

    private var style: Date.FormatStyle {
        Date.FormatStyle(locale: calendar.locale ?? .current, calendar: calendar, timeZone: calendar.timeZone)
    }

    public func day(at date: Date) -> Day? {
        days.last { $0.date <= date }
    }

    public func readout(of day: Day) -> Readout {
        var rows = [Readout.Row(value: Format.size(day.downloaded), label: "downloaded")]
        if day.uploaded > 0 { rows.append(.init(value: Format.size(day.uploaded), label: "sent")) }
        if day.files > 0 { rows.append(.init(value: "\(day.files)", label: day.files == 1 ? "file" : "files")) }
        return Readout(title: name(of: day.date), rows: rows)
    }

    public var description: String {
        let sum = Format.size(downloaded(inLast: days.count))
        var text = "\(Format.size(downloaded(inLast: 1))) today, \(sum) in \(days.count) days"
        if let most = days.max(by: { $0.downloaded < $1.downloaded }), most.downloaded > 0 {
            text += ", most on \(name(of: most.date)) with \(Format.size(most.downloaded))"
        }
        return text
    }
}
