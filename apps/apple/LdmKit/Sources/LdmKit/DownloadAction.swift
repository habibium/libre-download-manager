/// What the engine can do with downloads that are already in the list.
public enum DownloadAction: Sendable, CaseIterable {
    case pause
    case resume
    case limitSpeed
    case cancel
    case remove
    case deleteFile

    public func isPossible(in state: DownloadState) -> Bool {
        switch self {
        case .pause: state.canPause
        case .resume: state.canResume
        case .limitSpeed: !state.isFinished
        case .cancel: state.canCancel
        case .remove: true
        case .deleteFile: state == .completed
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
}

/// A question to answer before something is lost.
@MainActor
public struct Confirmation: Identifiable {
    public let id = 0
    public var title: String
    public var message: String
    public var keep = "Keep"
    public var goOn: String
    public var run: @MainActor () -> Void

    init(title: String, message: String, goOn: String, run: @escaping @MainActor () -> Void) {
        self.title = title
        self.message = message
        self.goOn = goOn
        self.run = run
    }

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

    static func removing(_ downloads: [Download], run: @escaping @MainActor () -> Void) -> Self {
        guard downloads.count == 1, let only = downloads.first else {
            return Self(
                title: "Remove \(downloads.count) Downloads?",
                message: "Some of them are not finished. The parts downloaded so far will be deleted.",
                goOn: "Remove", run: run)
        }
        return Self(
            title: "Remove Download?",
            message: "“\(only.filename)” is not finished. The part downloaded so far will be deleted.",
            goOn: "Remove", run: run)
    }

    static func deletingFiles(of downloads: [Download], run: @escaping @MainActor () -> Void) -> Self {
        guard downloads.count == 1, let only = downloads.first else {
            return Self(
                title: "Delete \(downloads.count) Files?", message: "They will be permanently deleted.",
                goOn: "Delete", run: run)
        }
        return Self(
            title: "Delete File?", message: "“\(only.filename)” will be permanently deleted.", goOn: "Delete", run: run)
    }

    static func clearing(run: @escaping @MainActor () -> Void) -> Self {
        Self(
            title: "Clear Failed Downloads Too?",
            message: "Some failed downloads could still be continued. The parts downloaded so far will be deleted.",
            goOn: "Clear", run: run)
    }
}
