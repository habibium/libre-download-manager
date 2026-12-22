import Foundation
import LdmKit
import Testing

@testable import LdmPhone

private func download(
    _ id: DownloadID, _ state: DownloadState, resumable: Bool? = nil, url: String = "https://a.test/1"
) -> Download {
    Download(id: id, url: url, filename: "\(id)", directory: "/", state: state, resumable: resumable)
}

struct BookkeepingTests {
    private let settings = EngineSettings(downloadDirectory: "/")

    @Test func onlyRunningDownloadsEnd() {
        var ended = EndedDownloads()
        #expect(ended.update(with: .snapshot([download(1, .downloading), download(2, .completed)], settings)).isEmpty)
        #expect(ended.update(with: .updated(download(2, .completed))).isEmpty)
        #expect(ended.update(with: .updated(download(1, .retrying))).isEmpty)
        #expect(ended.update(with: .updated(download(1, .completed))).map(\.id) == [1])
        #expect(ended.update(with: .updated(download(1, .completed))).isEmpty)
        _ = ended.update(with: .added(download(3, .queued)))
        #expect(ended.update(with: .updated(download(3, .paused))).isEmpty)
        _ = ended.update(with: .updated(download(3, .connecting)))
        #expect(ended.update(with: .updated(download(3, .failed))).map(\.id) == [3])
    }

    @Test func aSnapshotDoesNotHideAnEnd() {
        var ended = EndedDownloads()
        _ = ended.update(with: .snapshot([download(1, .downloading)], settings))
        #expect(ended.update(with: .snapshot([download(1, .completed)], settings)).map(\.id) == [1])
    }

    @Test func whatFailedOfflineContinuesOnline() {
        var failures = OfflineFailures()
        failures.add([download(1, .failed)])
        #expect(failures.networkChanged(isOnline: true).isEmpty)
        #expect(failures.networkChanged(isOnline: false).isEmpty)
        failures.add([download(2, .failed), download(3, .completed)])
        #expect(failures.networkChanged(isOnline: true) == [2])
        #expect(failures.networkChanged(isOnline: true).isEmpty)
    }

    @Test func knowsWhatNeedsTheApp() {
        #expect(download(1, .downloading, resumable: true).continuesInBackground == true)
        #expect(download(1, .downloading, resumable: false).continuesInBackground == false)
        #expect(download(1, .connecting).continuesInBackground == nil)
        #expect(download(1, .paused, resumable: false).continuesInBackground == nil)
        #expect(download(1, .downloading, resumable: true, url: "https://me:pw@a.test/").continuesInBackground == false)
    }

    @Test func sharedLinksArriveOnceAndInOrder() throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: folder) }
        let links = SharedLinks(folder: folder)
        #expect(links.take().isEmpty)
        try links.add(["https://a.test/2", "https://a.test/1"])
        try links.add(["https://a.test/3", "https://a.test/1"])
        #expect(links.take() == ["https://a.test/2", "https://a.test/1", "https://a.test/3"])
        #expect(links.take().isEmpty)
    }
}
