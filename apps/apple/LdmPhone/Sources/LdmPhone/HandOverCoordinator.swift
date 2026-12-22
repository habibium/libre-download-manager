import Foundation
import LdmKit

/// What the hand-over needs from the engine.
public protocol HandOverEngine: Sendable {
    func downloads() async -> [Download]
    /// Stops the running downloads that somebody else can continue and lists what they lack.
    func handOver(pieceSize: UInt64) async -> [PieceOrder]
    func takeBack(_ piece: FinishedPiece) async throws(EngineError)
    func endHandOver() async
    /// All downloads wait in the queue until `release`, without using up their retries.
    func hold() async
    func release() async
}

public protocol PieceDownloader: Sendable {
    func fetch(_ orders: [PieceOrder]) async
    /// Drops what is unfinished. Everything finished is in the inbox when this returns.
    func stop() async
}

/// Passes running downloads to the system when the app leaves the screen, and back to the engine.
///
/// Every step runs to its end before the next one starts, however fast the user switches apps.
public actor HandOverCoordinator {
    static let smallestPiece: UInt64 = 4 << 20
    static let largestPiece: UInt64 = 256 << 20
    /// Apple advises against thousands of tasks.
    static let mostPieces: UInt64 = 128
    /// How long to wait for new downloads to show whether they can be handed over. The system gives
    /// a woken app about 30 s in all.
    static let settlingTime = Duration.seconds(15)

    private let engine: any HandOverEngine
    private let downloader: any PieceDownloader
    private let inbox: PieceInbox
    private var last: Task<Void, Never>?
    private var isOnline = true

    public init(engine: any HandOverEngine, downloader: any PieceDownloader, inbox: PieceInbox) {
        self.engine = engine
        self.downloader = downloader
        self.inbox = inbox
    }

    /// The app leaves the screen and will soon be suspended.
    public func leave() async {
        await afterwards { await self.passOn() }
    }

    /// The app is on screen, also right after it was started: the system drops everything when the
    /// user ends the app, and nobody else would continue these downloads.
    public func comeBack() async {
        await afterwards { _ = await self.takeOver() }
    }

    /// The system has fetched everything and woken the app, which stays in the background.
    public func wake() async {
        await afterwards {
            // Finishes the files, fetches what has failed, and starts what was queued.
            let taken = await self.takeOver()
            await self.settle()
            // A server that refuses all pieces would wake the app again and again.
            if taken > 0 { await self.passOn() }
        }
    }

    /// Without a network the engine rests instead of failing.
    public func networkChanged(isOnline: Bool) async {
        await afterwards { await self.setOnline(isOnline) }
    }

    private func setOnline(_ isOnline: Bool) async {
        self.isOnline = isOnline
        if isOnline { await engine.release() } else { await engine.hold() }
    }

    private func afterwards(_ step: @escaping @Sendable () async -> Void) async {
        let previous = last
        let task = Task {
            await previous?.value
            await step()
        }
        last = task
        await task.value
    }

    private func passOn() async {
        // Only running downloads can be handed over. The system waits for a network by itself.
        if !isOnline { await engine.release() }
        let size = Self.pieceSize(for: await engine.downloads())
        let orders = await engine.handOver(pieceSize: size)
        if !isOnline { await engine.hold() }
        await downloader.fetch(orders)
    }

    /// Returns how many pieces the engine has accepted. It fetches the others itself.
    private func takeOver() async -> Int {
        await downloader.stop()
        var taken = 0
        for piece in inbox.pieces() {
            if (try? await engine.takeBack(piece)) != nil { taken += 1 }
            inbox.remove(piece)
        }
        inbox.clear()
        await engine.endHandOver()
        return taken
    }

    private func settle() async {
        let deadline = ContinuousClock.now + Self.settlingTime
        while ContinuousClock.now < deadline {
            let downloads = await engine.downloads()
            if downloads.allSatisfy({ !$0.state.isActive || $0.state != .connecting && $0.resumable != nil }) { return }
            try? await Task.sleep(for: .milliseconds(200))
        }
    }

    /// Small pieces lose little when the app comes back, but every piece is a task for the system.
    static func pieceSize(for downloads: [Download]) -> UInt64 {
        let missing = downloads.filter { $0.state.isActive && $0.resumable == true }.map { download in
            (download.total ?? 0) - min(download.downloaded, download.total ?? 0)
        }
        return min(max((missing.max() ?? 0) / mostPieces, smallestPiece), largestPiece)
    }
}
