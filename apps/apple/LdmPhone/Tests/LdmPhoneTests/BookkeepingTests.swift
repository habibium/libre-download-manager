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

    @Test func aTorrentEndsWhenItHasEverything() {
        var ended = EndedDownloads()
        // Only looks at its files, for example after a start of the app.
        _ = ended.update(with: .snapshot([download(1, .checking)], settings))
        #expect(ended.update(with: .updated(download(1, .seeding))).isEmpty)
        _ = ended.update(with: .updated(download(2, .downloading)))
        #expect(ended.update(with: .updated(download(2, .checking))).isEmpty)
        #expect(ended.update(with: .updated(download(2, .seeding))).map(\.id) == [2])
        #expect(ended.update(with: .updated(download(2, .completed))).isEmpty)
    }

    @Test func aSnapshotDoesNotHideAnEnd() {
        var ended = EndedDownloads()
        _ = ended.update(with: .snapshot([download(1, .downloading)], settings))
        #expect(ended.update(with: .snapshot([download(1, .completed)], settings)).map(\.id) == [1])
    }

    @Test func knowsWhatNeedsTheApp() {
        #expect(download(1, .downloading, resumable: true).continuesInBackground == true)
        #expect(download(1, .downloading, resumable: false).continuesInBackground == false)
        #expect(download(1, .connecting).continuesInBackground == nil)
        var torrent = download(1, .downloading, resumable: true)
        torrent.kind = .torrent
        #expect(torrent.continuesInBackground == false)
        #expect(download(1, .paused, resumable: false).continuesInBackground == nil)
        #expect(download(1, .downloading, resumable: true, url: "https://me:pw@a.test/").continuesInBackground == false)
    }

    @Test func foldersStayInsideTheDocuments() {
        let folders = AppFolders(home: URL(filePath: "/app"))
        #expect(folders.directory(named: " ") == nil)
        #expect(folders.directory(named: "Films/2026") == "/app/Documents/Films/2026")
        #expect(folders.directory(named: "/../../Library/./x") == "/app/Documents/Library/x")
        #expect(folders.directory(named: "../..") == nil)
    }
}
