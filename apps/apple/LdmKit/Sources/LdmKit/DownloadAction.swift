/// What the engine can do with downloads that are already in the list.
public enum DownloadAction: Sendable, CaseIterable {
    case pause
    case resume
    /// Starts a waiting one now, whatever its plan or the hours for downloads say.
    case startNow
    /// Plans the start, or changes the plan.
    case startLater
    case moveInQueue
    /// Also the priority.
    case limitSpeed
    /// Also into another folder.
    case rename
    case unpack
    case openUnpacked
    /// Lets the browser or the user give it a new address.
    case renewLink
    case lookForVideo
    case cancel
    case remove
    case removeWithFile

    public func isPossible(for download: Download) -> Bool {
        let state = download.state
        return switch self {
        case .pause: state.canPause
        case .resume: state.canResume
        case .startNow: state == .queued
        case .startLater: !state.hasFile && state != .checking && state != .processing
        case .moveInQueue: state == .queued && download.startAt == nil
        case .limitSpeed: !state.isFinished && !state.hasFile
        // Until its end, a video belongs to the program that fetches it.
        case .rename: state != .checking && state != .processing && (download.kind != .media || state.hasFile)
        case .unpack: download.canBeUnpacked
        case .openUnpacked: download.unpacked != nil
        case .renewLink: download.kind == .http && (state == .failed || state == .paused)
        case .lookForVideo: download.isPage && state == .completed
        case .cancel: state.canCancel
        case .remove: true
        case .removeWithFile: state.hasFile
        }
    }
}

extension DownloadState {
    /// What resuming means in this state.
    public var resumeLabel: String {
        switch self {
        case .failed: "Retry"
        case .cancelled: "Download Again"
        default: "Resume"
        }
    }

    public var pauseLabel: String { self == .seeding ? "Stop Seeding" : "Pause" }
}

/// A question to answer before something is lost for good.
@MainActor
public struct Confirmation: Identifiable {
    public let id = 0
    public var title: String
    public var message: String
    public let keep = "Keep"
    public var goOn: String
    public var run: @MainActor () -> Void

    static func cancelling(_ downloads: [Download], run: @escaping @MainActor () -> Void) -> Self {
        guard downloads.count == 1, let only = downloads.first else {
            return Self(
                title: "Cancel \(downloads.count) Downloads?",
                message: "The parts downloaded so far will be deleted.", goOn: "Cancel Downloads", run: run)
        }
        return Self(
            title: "Cancel Download?", message: "The part of “\(only.filename)” downloaded so far will be deleted.",
            goOn: "Cancel Download", run: run)
    }

    static func startingOver(_ download: Download, run: @escaping @MainActor () -> Void) -> Self {
        Self(
            title: "Start Over?",
            message: "The part of “\(download.filename)” downloaded so far will be deleted.", goOn: "Start Over",
            run: run)
    }
}

/// What disappeared from the list and can still come back.
public struct Removal: Sendable, Equatable, Identifiable {
    public let id: Int
    public let ids: Set<DownloadID>
    /// "“a.iso” removed"
    public let title: String
    let withFiles: Bool
    /// Were running or waiting, and do that again after an undo.
    let paused: [Download]
}
