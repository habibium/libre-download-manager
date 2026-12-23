import Foundation
import Testing

@testable import LdmKit

private func plain(_ text: String) -> String { text.replacing("\u{a0}", with: " ") }

struct AxisTests {
    @Test func axesEndAtRoundNumbers() {
        let cases: [(UInt64, UInt64, Int)] = [
            (0, 1_000_000, 2), (1, 1_000, 2), (1_000, 1_000, 2), (1_001, 1_500, 3), (17_200_000, 20_000_000, 2),
            (23_000_000, 25_000_000, 0), (31_000_000, 40_000_000, 2), (900, 1_000, 2),
        ]
        for (highest, top, count) in cases {
            let scale = AxisScale(upTo: highest)
            #expect(scale.top >= highest)
            #expect(scale.lines.last == scale.top)
            #expect((2...3).contains(scale.lines.count), "\(highest)")
            if count > 0 { #expect(scale.top == top, "\(highest)") }
        }
        #expect(AxisScale(upTo: .max).top > 0)
        #expect(plain(AxisScale.label(20_000_000)) == "20 MB")
        #expect(plain(AxisScale.label(2_500)) == "2.5 kB")
    }
}

struct SpeedGraphTests {
    @Test func grows() {
        #expect(SpeedGraph(received: [1]).seconds == 60)
        #expect(SpeedGraph(received: Array(repeating: 1, count: 61)).seconds == 120)
        #expect(SpeedGraph(received: Array(repeating: 1, count: 500)).seconds == 300)
        #expect(SpeedGraph(received: Array(repeating: 1, count: 500)).received.count == 300)
    }

    @Test func endsNow() {
        let graph = SpeedGraph(received: [1_000, 2_000, 3_000])
        #expect(graph.received.map(\.second) == [-2, -1, 0])
        #expect(graph.readout(at: 0) == Readout(title: "Now", rows: [.init(value: "3.0\u{a0}kB/s")]))
        #expect(plain(graph.readout(at: -2).spoken) == "2 s ago, 1.0 kB/s")
        #expect(graph.readout(at: -3).rows == [.init(value: "Not running")])
        #expect(graph.readout(at: -999).title == "59\u{a0}s ago")
        #expect(plain(graph.startLabel) == "1 min ago")
    }

    @Test func sentIsShownOnlyIfThereIsAny() {
        #expect(SpeedGraph(received: [1], sent: [0, 0]).sent.isEmpty)
        let graph = SpeedGraph(received: [5_000, 5_000], sent: [0, 9_000])
        #expect(graph.scale.top >= 9_000)
        #expect(plain(graph.readout(at: 0).spoken) == "Now, 5.0 kB/s received, 9.0 kB/s sent")
    }

    @Test func aLimitFarAboveTheLineIsLeftOut() {
        #expect(SpeedGraph(received: [4_000], limit: 8_000).limit == 8_000)
        #expect(SpeedGraph(received: [4_000], limit: 8_000).scale.top == 10_000)
        #expect(SpeedGraph(received: [4_000], limit: 9_000).limit == nil)
        #expect(SpeedGraph(received: [0], limit: 9_000).limit == 9_000)
        #expect(SpeedGraph(received: [4_000]).limit == nil)
    }

    @Test func isDescribed() {
        let graph = SpeedGraph(received: [3_200_000], sent: [1_000], limit: 5_000_000, average: 2_900_000)
        #expect(
            plain(graph.description)
                == "3.2 MB/s, 2.9 MB/s on average, 1.0 kB/s sent, limited to 5.0 MB/s")
        let ended = SpeedGraph(received: [1_000], isLive: false)
        #expect(plain(ended.description) == "1.0 kB/s at the end")
        #expect(ended.readout(at: 0).title == "At the end")
        #expect(ended.endLabel == "end")
        #expect(SpeedGraph(received: [0, 0]).isEmpty)
    }
}

struct PartMapTests {
    private let map = PartMap(
        cells: [100, 40, 0, 0, 100, 100, 0, 0], total: 8_000,
        connections: [.init(position: 1_400, speed: 2_000), .init(position: 7_999, speed: 3_000)])

    @Test func connectionsHaveACell() {
        #expect(map.marks == [1, 7])
        #expect(PartMap(cells: [0], total: 0, connections: [.init(position: 9, speed: 0)]).marks == [0])
        #expect(PartMap(cells: [], total: 9, connections: [.init(position: 9, speed: 0)]).marks == [0])
    }

    @Test func isDescribed() {
        #expect(plain(map.description) == "42 % there, 2 gaps, 2 connections")
        #expect(plain(map.connectionSummary!) == "2 connections with 2.0 kB/s to 3.0 kB/s each")
        #expect(plain(map.readout(at: 1).spoken) == "1.0 kB to 2.0 kB, 40 % there, 2.0 kB/s connection")
        let one = PartMap(cells: [0], total: 9, connections: [.init(position: 0, speed: 1_000)])
        #expect(plain(one.connectionSummary!) == "1 connection with 1.0 kB/s")
        #expect(PartMap(cells: [100], total: 9, connections: []).connectionSummary == nil)
        #expect(PartMap(cells: [100, 100], total: 9, connections: []).isComplete)
    }

    @Test func squaresStayLargeEnough() {
        #expect(PartMap.columns(for: 600) == 64)
        #expect(PartMap.columns(for: 575) == 32)
        #expect(PartMap.columns(for: 200) == 16)
        let full = PartMap(cells: Array(repeating: 0, count: 256), total: 1, connections: [])
        #expect([600.0, 400, 200].map(full.rows) == [4, 8, 16])
    }
}

struct DayGraphTests {
    private var berlin: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "Europe/Berlin")!
        calendar.locale = Locale(identifier: "en_GB")
        return calendar
    }
    /// Monday, 21 December 2026, 11:00 in Berlin.
    private let now = Date(timeIntervalSince1970: 1_797_847_200)

    @Test func hoursBecomeDaysOfTheUsersTimeZone() {
        let hour: UInt64 = 3_600
        let current = UInt64(now.timeIntervalSince1970)
        // 23:00 UTC on the day before is midnight in Berlin.
        let hours = [
            Traffic(hour: current - 12 * hour, downloaded: 5), Traffic(hour: current - 11 * hour, downloaded: 7),
            Traffic(hour: current, downloaded: 1, uploaded: 2, files: 3),
            Traffic(hour: current + 48 * hour, downloaded: 99), Traffic(hour: current - 900 * hour, downloaded: 99),
        ]
        let graph = DayGraph(hours: hours, now: now, calendar: berlin)
        #expect(graph.days.count == 31)
        #expect(graph.days.suffix(2).map(\.downloaded) == [5, 8])
        #expect(graph.downloaded(inLast: 1) == 8)
        #expect(graph.downloaded(inLast: 31) == 13)
        #expect(graph.uploaded == 2)
        #expect(plain(graph.readout(of: graph.days.last!).spoken).hasSuffix("8 B downloaded, 2 B sent, 3 files"))
    }

    @Test func aDayWithoutAnHourIsADay() {
        // 30 March 2026, the day after the clocks went forward.
        let graph = DayGraph(hours: [], now: Date(timeIntervalSince1970: 1_774_864_800), calendar: berlin)
        #expect(Set(graph.days.map(\.date)).count == 31)
        #expect(graph.days.allSatisfy { berlin.component(.hour, from: $0.date) == 0 })
    }

    @Test func daysHaveNames() {
        let graph = DayGraph(hours: [], now: now, calendar: berlin)
        #expect(graph.name(of: graph.days.last!.date).contains("21 December"))
        #expect(graph.shortName(of: graph.days.last!.date) == "Today")
        #expect(graph.shortName(of: graph.days[23].date) == "14 Dec")
        #expect(graph.labelledDates.count == 5)
        #expect(graph.day(at: now)?.date == graph.days.last?.date)
        #expect(graph.day(at: .distantPast) == nil)
        #expect(plain(graph.description) == "0 B today, 0 B in 31 days")
    }
}

struct WorkloadTests {
    @Test func countsWhatIsLeft() {
        let work = Workload([
            download(1, .downloading, downloaded: 40), download(2, .queued), download(3, .seeding, downloaded: 100),
            download(4, .paused), download(5, .completed),
        ])
        #expect((work.running, work.waiting, work.seeding, work.needed) == (1, 1, 1, 160))
        #expect(plain(work.summary(speed: 2)) == "1 running, 1 waiting, 1 seeding · 1 min 20 s left")
        #expect(plain(work.summary(speed: 0)) == "1 running, 1 waiting, 1 seeding")
        let unknown = Workload([download(1, .downloading, total: nil), download(2, .queued)])
        #expect(plain(unknown.summary(speed: 2)) == "1 running, 1 waiting")
        #expect(!Workload([download(1, .queued)]).isBusy)
    }
}

struct ShortageTests {
    private let gigabyte: UInt64 = 1_000_000_000

    @Test func onlyDownloadsThatWillRunNeedSpace() {
        let needs = Shortage.needs(of: [
            download(1, .downloading, downloaded: 30, folder: "/a"), download(2, .queued, folder: "/a"),
            download(3, .paused, folder: "/a"), download(4, .completed, folder: "/a"),
            download(5, .retrying, downloaded: 30, folder: "/b"), download(6, .downloading, total: nil, folder: "/c"),
        ])
        #expect(needs == ["/a": 170, "/b": 70])
    }

    @Test func foldersOnOneDriveShareItsSpace() {
        let needs = ["/a": 6 * gigabyte, "/b": 6 * gigabyte]
        #expect(Shortage.worst(needs) { .init(id: $0, free: 10 * gigabyte) } == nil)
        let shortage = Shortage.worst(needs) { _ in .init(id: "x", free: 10 * gigabyte) }
        #expect(shortage == Shortage(folder: "/a", missing: 2 * gigabyte + Shortage.reserve))
        #expect(plain(shortage!.description).hasPrefix("The queue needs 2.0 GB more"))
    }

    @Test func theDriveThatLacksMostIsNamed() {
        #expect(Shortage.worst(["/a": 5, "/b": 900]) { .init(id: $0, free: 0) }?.folder == "/b")
        #expect(Shortage.worst(["/a": 0]) { .init(id: $0, free: 0) } == nil)
        #expect(Shortage.worst(["/a": 5]) { _ in nil } == nil)
    }

    @Test func aRealDriveAnswersForAFolderThatIsStillMissing() throws {
        let drive = try #require(Shortage.drive(of: "/tmp/does/not/exist"))
        #expect(drive.free > 0)
        #expect(drive.id == Shortage.drive(of: "/tmp")?.id)
    }
}

struct FileTreeTests {
    private var tree = FileTree(film)

    private func names(_ tree: FileTree) -> [String] { tree.rows.map { "\($0.depth) \($0.node.name)" } }

    @Test func isSortedLikeInAFileManager() {
        #expect(names(tree) == ["0 Film", "1 Extras", "1 Part 2.mkv", "1 Part 10.mkv"])
    }

    @Test mutating func foldersOpen() {
        tree.toggleOpen(tree.rows[1].id)
        #expect(names(tree).count == 6)
        tree.toggleOpen(tree.rows[0].id)
        #expect(names(tree) == ["0 Film"])
    }

    @Test mutating func foldersSumUpWhatIsChosen() {
        #expect(tree.chosen == [0, 1, 2])
        #expect(tree.rows[0].node.choice == .some)
        #expect(tree.rows[0].node.size == 210)
        #expect(tree.rows[0].node.fraction == 0.6)
        #expect(plain(tree.summary) == "3 of 4 files, 200 B")
        tree.toggle(tree.rows[1].id)
        #expect(tree.chosen == [0, 1, 2, 3])
        #expect(plain(tree.summary) == "4 files, 210 B")
        tree.toggle(tree.rows[1].id)
        #expect(tree.chosen == [0, 2])
        tree.choose(tree.rows[0].id, false)
        #expect(tree.chosen.isEmpty)
        #expect(tree.rows[0].node.choice == .nothing)
    }

    @Test mutating func progressKeepsWhatTheUserHasChosen() {
        tree.choose(tree.rows[0].id, false)
        var files = film
        files[0].downloaded = 100
        let isSame = tree.update(files)
        #expect(isSame)
        #expect(tree.chosen.isEmpty)
        let isShorter = tree.update(Array(files.dropLast()))
        let isAnother = tree.update(files.map { TorrentFile(index: $0.index + 9, path: $0.path, size: 1) })
        #expect(!isShorter && !isAnother)
    }

    @Test func aSingleFileHasNoFolder() {
        let tree = FileTree([TorrentFile(index: 0, path: "a.iso", size: 5)])
        #expect(tree.rows.map(\.node.name) == ["a.iso"])
        #expect(plain(tree.summary) == "5 B")
        #expect(FileTree([]).isEmpty)
    }

    @Test func thousandsOfFilesAreQuick() {
        let files = (0..<3_000).map { TorrentFile(index: $0, path: "x/\($0 % 50)/\($0).txt", size: 1) }
        let started = ContinuousClock.now
        var tree = FileTree(files)
        for _ in 0..<10 { tree.update(files) }
        #expect(tree.rows.count == 51)
        #expect(ContinuousClock.now - started < .seconds(2))
    }
}
