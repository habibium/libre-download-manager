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
        /// Opens the page and waits until the download is clicked there again.
        case newLink
        case enterLink
        case stopWaiting
        /// For sites that ask for a name and a password.
        case addLogin
        /// Those for videos.
        case getPrograms
        case checkProxy

        public var title: String {
            switch self {
            case .retry: "Retry"
            case .startOver: "Start Over"
            case .chooseFolder: "Choose Another Folder…"
            case .freeSpace: "Free Up Space"
            case .openPage: "Open in Browser"
            case .newLink: "Get New Link"
            case .enterLink: "Enter New Link…"
            case .stopWaiting: "Stop Waiting"
            case .addLogin: "Add Login…"
            case .getPrograms: "Programs for Videos…"
            case .checkProxy: "Proxy Settings…"
            }
        }

        public var symbol: String {
            switch self {
            case .retry, .startOver: "arrow.clockwise"
            case .chooseFolder: "folder"
            case .freeSpace: "internaldrive"
            case .openPage: "safari"
            case .newLink: "link.badge.plus"
            case .enterLink: "link"
            case .stopWaiting: "xmark"
            case .addLogin: "key"
            case .getPrograms: "film"
            case .checkProxy: "network"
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
    static let password = Advice(
        "The server wants a name and a password. A saved login is used for everything from there.",
        .addLogin, .openPage, .retry)
    static let expired = Advice(
        "The link has expired. Click the download in the browser again, and it goes on here.",
        .newLink, .enterLink, .retry)
    static let expiredElsewhere = Advice(
        "The link has expired. Copy a new one from its page and enter it here. The download then goes on.",
        .enterLink, .openPage, .retry)
    static let awaited = Advice(
        "Click the download in the browser. It goes on here instead of starting again.", .stopWaiting, .enterLink)
    static let insecure = Advice(
        "A login is not sent where others could read it. Look for an address that begins with https.",
        .enterLink, .openPage)
    static let proxy = Advice("The proxy is in the settings, under Network.", .checkProxy, .retry)
    static let noPrograms = Advice("The settings for videos get what is missing or old.", .getPrograms, .retry)
    static let video = Advice("Look at the page in the browser to see whether it plays there.", .retry, .openPage)
    static let noVideo = Advice("Look at the page in the browser. The video may have another one.", .openPage, .retry)
    static let videoLogin = Advice(
        "Log in to the site in the browser and start the download there, with the extension of this app.",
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
        case 401: return password
        case 403: return signIn
        case 407: return proxy
        case 404, 410: return gone
        case 429, 500...599: return busy
        default: break
        }
        return if has("nobody who") {
            nobodyOnline
        } else if has("the proxy") {
            proxy
        } else if has("only sent over a secure connection") {
            insecure
        } else if has("name or password", "name and a password") {
            password
        } else if has("programs for videos", "needs ffmpeg", "yt-dlp does not understand", "yt-dlp cannot be started") {
            noPrograms
        } else if has("no video") {
            noVideo
        } else if has("log in", "logged in", "want a login") {
            videoLogin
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
    public func advice(_ abilities: Abilities) -> Advice {
        var advice = Advice.on(error ?? "")
        if awaitsLink {
            advice = .awaited
        } else if needsNewLink {
            let asksForPassword = advice == .password
            advice = abilities.hearsFromBrowser ? .expired : .expiredElsewhere
            // Nobody can tell from here which of the two it is.
            if asksForPassword { advice.steps.insert(.addLogin, at: 0) }
        } else if kind == .media, advice == .unknown {
            advice = .video
        }
        let hasPage = Links.isWebLink(page ?? url)
        advice.steps.removeAll { step in
            switch step {
            case .openPage: !hasPage
            // Without a page nobody knows where to click.
            case .newLink: !abilities.hearsFromBrowser || !(page.map { Links.isWebLink($0) } ?? false)
            case .getPrograms, .checkProxy: !abilities.opensSettings
            case .enterLink: kind != .http
            case .chooseFolder: !abilities.choosesFolders
            default: false
            }
        }
        if advice.steps.isEmpty { advice.steps = [.retry] }
        return advice
    }

    /// The address of a file that turned out to be a web page.
    var pageLink: String? { isPage && Links.isWebLink(url) ? url : nil }

    /// Where the browser finds the download.
    public var pageToOpen: String { page.flatMap { Links.isWebLink($0) ? $0 : nil } ?? url }

    /// The reason of a failure as a sentence.
    public var reason: String {
        Format.sentence(Advice.plain(error ?? "it is not known why"))
    }

    /// What a row says instead of the usual, if the user has to do something.
    public var request: String? { awaitsLink ? "Click the download in the browser" : nil }
}
