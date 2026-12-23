import Foundation
import Observation
import Testing

@testable import LdmKit

@MainActor
struct DownloadListTests {
    let list = DownloadList()

    private func ids(_ items: [DownloadItem]) -> [DownloadID] { items.map(\.id) }

    /// Counts how often something that `read` looks at changes.
    private func changes(of read: () -> Void, during action: () -> Void) -> Int {
        final class Counter: @unchecked Sendable { var count = 0 }
        let counter = Counter()
        withObservationTracking(read) { counter.count += 1 }
        action()
        return counter.count
    }

    @Test func aSnapshotIsShownNewestFirst() {
        list.replaceAll((1...300).map { download($0, .paused) })
        #expect(ids(list.items) == (1...300).reversed())
        #expect(list[300]?.filename == "300.iso")
    }

    @Test func progressTouchesOnlyItsOwnRow() throws {
        list.replaceAll([download(1, .downloading), download(2, .downloading)])
        let (first, second) = (try #require(list[1]), try #require(list[2]))
        let progress = { list.upsert(download(1, .downloading, downloaded: 50)) }
        let shape = {
            _ = (list.items, list.visible, list.canPauseAny, list.canResumeAny, list.canClear, list.isBusy)
            _ = (first.state, first.filename, first.priority, first.isVerified, second.download)
        }
        #expect(changes(of: shape, during: progress) == 0)
        #expect(
            changes(of: { _ = first.download }, during: { list.upsert(download(1, .downloading, downloaded: 60)) }) == 1
        )
        #expect(
            changes(of: { _ = first.download }, during: { list.upsert(download(1, .downloading, downloaded: 60)) }) == 0
        )
        #expect(first.download.downloaded == 60)
    }

    @Test func newDownloadsAppearOnTop() {
        list.replaceAll([download(1, .completed), download(4, .queued)])
        list.upsert(download(5, .queued))
        list.upsert(download(2, .queued))
        #expect(ids(list.items) == [5, 4, 2, 1])
    }

    @Test func removingAnUnknownDownloadIsHarmless() {
        list.replaceAll([download(1, .queued), download(2, .queued)])
        list.remove([9])
        list.remove([1])
        #expect(ids(list.items) == [2])
        #expect(list[1] == nil)
    }

    @Test func aNewSnapshotKeepsSurvivingEntries() throws {
        list.replaceAll((1...5).map { download($0, .downloading) })
        let survivor = try #require(list[3])
        list.replaceAll([download(1, .paused), download(3, .completed), download(6, .queued), download(7, .queued)])
        #expect(ids(list.items) == [7, 6, 3, 1])
        #expect(list[3] === survivor)
        #expect(survivor.state == .completed)
        #expect(list[2] == nil)
        list.replaceAll([])
        #expect(list.isEmpty)
        #expect(list[1] == nil)
    }

    @Test func everyDownloadIsEitherActiveOrFinished() {
        for state in DownloadState.allCases {
            #expect(DownloadFilter.all.accepts(state))
            #expect(DownloadFilter.active.accepts(state) != DownloadFilter.finished.accepts(state))
        }
    }

    @Test func filterAndSearchFollowChanges() {
        list.replaceAll([download(1, .downloading, name: "Fedora.iso"), download(2, .completed, name: "arch.iso")])
        list.filter = .active
        #expect(ids(list.visible) == [1])
        list.upsert(download(1, .completed, name: "Fedora.iso"))
        #expect(list.visible.isEmpty)
        list.filter = .finished
        list.search = " fed "
        #expect(ids(list.visible) == [1])
        list.search = ""
        #expect(ids(list.visible) == [2, 1])
    }

    @Test func knowsWhatIsPossible() {
        list.replaceAll([download(1, .failed)])
        #expect((list.canPauseAny, list.canResumeAny, list.canClear) == (false, false, true))
        list.upsert(download(2, .paused))
        #expect(list.canResumeAny)
        list.upsert(download(2, .queued))
        #expect((list.canPauseAny, list.canResumeAny) == (true, false))
    }

    @Test func whatWasRemovedStaysAwayWhileTheEngineGoesOn() {
        list.replaceAll([download(1, .downloading), download(2, .completed)])
        list.hidden = [1]
        #expect(ids(list.visible) == [2])
        #expect(!list.canPauseAny && !list.isBusy)
        list.upsert(download(1, .paused))
        #expect(ids(list.items) == [2])
        list.replaceAll([download(1, .paused), download(2, .completed), download(3, .queued)])
        #expect(ids(list.items) == [3, 2])
        list.hidden = []
        #expect(ids(list.items) == [3, 2, 1])
    }
}
