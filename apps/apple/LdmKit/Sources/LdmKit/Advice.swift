/// What helps against an error. The engine describes the reason in words fit for the user, so this
/// looks for the words that decide what to do next.
public struct Advice: Sendable, Equatable {
    public enum Step: Sendable {
        case retry
        /// Forgets what has arrived so far.
        case startOver
        case chooseFolder
        case freeSpace
        /// The browser signs in or finds the new address.
        case openPage

        public var title: String {
            switch self {
            case .retry: "Retry"
            case .startOver: "Start Over"
            case .chooseFolder: "Choose Another Folder…"
            case .freeSpace: "Free Up Space"
            case .openPage: "Open in Browser"
            }
        }

        public var symbol: String {
            switch self {
            case .retry, .startOver: "arrow.clockwise"
            case .chooseFolder: "folder"
            case .freeSpace: "internaldrive"
            case .openPage: "safari"
            }
        }
    }

    public var hint: String
    /// The most helpful one first.
    public var steps: [Step]

    private init(_ hint: String, _ steps: Step...) {
        self.hint = hint
        self.steps = steps
    }

    static let signIn = Advice(
        "The page may want you to sign in again. Do that in the browser and start the download there.",
        .openPage, .retry)
    static let gone = Advice(
        "The file has moved or no longer exists. Its page may have a new link.", .openPage, .retry)
    static let busy = Advice("The server has a problem of its own. Try again later.", .retry)
    static let noSpace = Advice(
        "The drive is full. What has arrived so far is kept.", .freeSpace, .chooseFolder, .retry)
    static let noAccess = Advice("The app cannot save files in this folder.", .chooseFolder, .retry)
    static let noFolder = Advice(
        "Its drive may not be connected. What has arrived so far is kept.", .retry, .chooseFolder)
    static let tooLarge = Advice("The drive of this folder cannot hold files as large as this one.", .chooseFolder)
    static let changed = Advice(
        "The file on the server is not the one that was started, so the download cannot continue.",
        .startOver, .openPage)
    static let damaged = Advice(
        "The file differs from the published one. It may be damaged or changed. Do not use it.",
        .startOver, .openPage)
    static let unsafe = Advice(
        "The connection may not be private. Look at the page in the browser and check the date of this device.",
        .openPage, .retry)
    static let noConnection = Advice(
        "Check your internet connection. What has arrived so far is kept.", .retry, .openPage)
    static let nobodyOnline = Advice(
        """
        Torrents come from other people who have the file. Leave it in the list and try again at another time of day.
        """, .retry)
    static let torrentGone = Advice(
        "Remove it from the list, then open the torrent file or magnet link again.", .retry)
    static let unknown = Advice("", .retry)

    public static func on(_ error: String) -> Advice {
        let error = error.lowercased()
        func has(_ words: String...) -> Bool { words.contains { error.contains($0) } }
        switch status(error) {
        case 401, 403, 407: return signIn
        case 404, 410: return gone
        case 429, 500...599: return busy
        default: break
        }
        return if has("nobody who") {
            nobodyOnline
        } else if has("torrent file is gone") {
            torrentGone
        } else if has("checksum", "does not match", "damaged") {
            damaged
        } else if has("no space left", "disk is full", "quota exceeded", "not enough space") {
            noSpace
        } else if has("folder is not available") {
            noFolder
        } else if has("file too large") {
            tooLarge
        } else if has(
            "permission denied", "no permission", "read-only", "no such file", "not a directory", "not permitted")
        {
            noAccess
        } else if has("web page instead") {
            signIn
        } else if has("different file", "keeps changing") {
            changed
        } else if has("certificate") {
            unsafe
        } else if has(
            "cannot find the server", "cannot connect", "no response", "connection lost", "does not respond")
        {
            noConnection
        } else {
            unknown
        }
    }

    /// From "the server answered 403 forbidden".
    private static func status(_ error: String) -> Int {
        guard let answer = error.firstMatch(of: /server answered (\d+)/) else { return 0 }
        return Int(answer.1) ?? 0
    }

    /// Without the number that the system gives its errors.
    public static func plain(_ text: String) -> String {
        text.replacing(/\ \(os error \d+\)/, with: "")
    }
}

extension Download {
    /// What to do about a failed download, as far as it is possible for this one.
    public func advice(canChooseFolder: Bool) -> Advice {
        var advice = Advice.on(error ?? "")
        // The same torrent is never in the list twice, so it cannot be added again for another folder.
        let canMove = canChooseFolder && kind == .http && !url.isEmpty
        advice.steps.removeAll { $0 == .openPage && !Links.isWebLink(url) || $0 == .chooseFolder && !canMove }
        if advice.steps.isEmpty { advice.steps = [.retry] }
        return advice
    }

    /// The reason of a failure as a sentence.
    public var reason: String {
        let reason = Advice.plain(error ?? "it is not known why")
        return reason.prefix(1).uppercased() + reason.dropFirst()
    }
}
