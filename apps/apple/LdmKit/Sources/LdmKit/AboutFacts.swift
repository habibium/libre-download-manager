import Foundation

/// A line about a download that seldom changes.
public struct Fact: Sendable, Equatable, Identifiable {
    public let title: String
    public let value: String
    /// Worth copying.
    public var isCopyable = false
    /// What to copy, if it is not what is shown.
    public var hidden: String?
    public var copy: String { hidden ?? value }
    public var id: String { title }
}

extension Fact {
    @MainActor
    public static func about(_ download: Download, _ details: DetailsModel) -> [Fact] {
        var facts: [Fact] = []
        func add(_ title: String, _ value: String?, isCopyable: Bool = false, hidden: String? = nil) {
            guard let value, !value.isEmpty else { return }
            facts.append(Fact(title: title, value: value, isCopyable: isCopyable, hidden: hidden))
        }
        let hasEnded = download.state.hasFile || download.state.isFinished
        if let media = details.media {
            add("Title", media.title == download.filename ? nil : media.title)
            add("From", [media.author, media.site].filter { !$0.isEmpty }.joined(separator: " · "))
            add("Length", media.duration.map(Format.playingTime))
            add("Quality", media.quality)
        }
        add("Address", Links.withoutPassword(download.url), isCopyable: true, hidden: download.url)
        let page = download.page == download.url ? nil : download.page
        add("Page", page.map(Links.withoutPassword), isCopyable: true, hidden: page)
        add("Added", date(download.createdAt))
        add("Starts", download.state == .queued ? download.startAt.flatMap(date) : nil)
        add("Finished", hasEnded ? download.finishedAt.flatMap(date) : nil)
        add("Time Taken", timeTaken(details))
        if let checksum = details.checksum {
            let (kind, digits) = Checksum.display(checksum)
            let title = kind == "Checksum" ? kind : "\(kind) Checksum"
            add(outcome(of: download).map { "\(title) · \($0)" } ?? title, digits, isCopyable: true)
        }
        add("Unpacked To", download.unpacked.map { ($0 as NSString).lastPathComponent })
        add("Speed Limit", download.speedLimit > 0 ? Format.speed(download.speedLimit) : nil)
        add("Can Be Resumed", resumable(download))
        add("Info Hash", details.infoHash, isCopyable: true)
        add("Trackers", details.trackers.joined(separator: "\n"))
        return facts
    }

    private static func outcome(of download: Download) -> String? {
        if download.isVerified { return "Verified" }
        if download.state == .checking { return "Checking" }
        return download.state.hasFile ? "Not compared" : nil
    }

    private static func resumable(_ download: Download) -> String? {
        guard !download.state.hasFile, download.kind == .http, let isResumable = download.resumable else { return nil }
        return isResumable ? "Yes" : "No, the server only sends the whole file. After a pause it starts over"
    }

    /// "12 min with 3.4 MB/s on average"
    @MainActor
    private static func timeTaken(_ details: DetailsModel) -> String? {
        guard details.activeSeconds > 0 else { return nil }
        let time = Format.duration(details.activeSeconds)
        return details.averageSpeed > 0 ? "\(time) with \(Format.speed(details.averageSpeed)) on average" : time
    }

    private static func date(_ date: Date) -> String? {
        date.timeIntervalSince1970 > 0 ? date.formatted(date: .abbreviated, time: .shortened) : nil
    }
}

extension Download {
    /// "Downloading · High priority", without the reason of a failure.
    public var statusLine: String {
        var parts = [state == .failed ? "Failed" : Advice.plain(text.status)]
        if !state.hasFile, !state.isFinished, priority != .normal { parts.append("\(priority.title) priority") }
        if isVerified { parts.append("Verified") }
        return parts.filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// "1.2 GB of 4.7 GB · 26 %"
    public var amountLine: String {
        guard let progress, !text.size.isEmpty else { return text.size }
        return "\(text.size) · \(Int(progress * 100))\(Format.space)%"
    }
}
