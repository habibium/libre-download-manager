import Foundation

#if canImport(FoundationNetworking)
    import FoundationNetworking
#endif

/// Fetches pieces with a `URLSession`, in the app one that goes on while the app is suspended.
public final class SessionDownloader: NSObject, PieceDownloader, @unchecked Sendable {
    /// After this time the engine continues even if the system still holds on to a task.
    static let stopTimeout = Duration.seconds(5)

    private let inbox: PieceInbox
    private let queue = OperationQueue()
    private let allDelivered: @Sendable () -> Void
    private var session: URLSession!

    /// `allDelivered` is called when the system has reported everything it did while the app was
    /// suspended.
    public init(
        configuration: URLSessionConfiguration, inbox: PieceInbox, allDelivered: @escaping @Sendable () -> Void = {}
    ) {
        self.inbox = inbox
        self.allDelivered = allDelivered
        super.init()
        queue.maxConcurrentOperationCount = 1
        configuration.urlCache = nil
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        session = URLSession(configuration: configuration, delegate: self, delegateQueue: queue)
    }

    #if os(iOS)
        /// The system starts the app again for a session with this identifier.
        public static func background(identifier: String) -> URLSessionConfiguration {
            let configuration = URLSessionConfiguration.background(withIdentifier: identifier)
            configuration.sessionSendsLaunchEvents = true
            configuration.isDiscretionary = false
            return configuration
        }
    #endif

    public func fetch(_ orders: [PieceOrder]) async {
        for order in orders {
            guard let url = URL(string: order.url) else { continue }
            var request = URLRequest(url: url)
            for (name, value) in order.headers { request.setValue(value, forHTTPHeaderField: name) }
            let task = session.downloadTask(with: request)
            // Survives with the task when the app is ended.
            task.taskDescription = String(order.download)
            #if canImport(Darwin)
                task.countOfBytesClientExpectsToReceive = Int64(order.length)
            #endif
            task.resume()
        }
    }

    public func stop() async {
        let deadline = ContinuousClock.now + Self.stopTimeout
        while true {
            let tasks = await unfinished()
            if tasks.isEmpty || ContinuousClock.now > deadline { break }
            for task in tasks { task.cancel() }
            try? await Task.sleep(for: .milliseconds(20))
        }
        // What had already finished is still on its way through the queue.
        await withCheckedContinuation { continuation in
            queue.addOperation { continuation.resume() }
        }
    }

    func unfinished() async -> [URLSessionTask] {
        await withCheckedContinuation { continuation in
            session.getAllTasks { continuation.resume(returning: $0) }
        }
    }
}

extension SessionDownloader: URLSessionDownloadDelegate {
    public func urlSession(
        _ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo location: URL
    ) {
        // Anything else than a part is an error message. The engine asks again and explains it.
        guard let response = downloadTask.response as? HTTPURLResponse, response.statusCode == 206,
            let download = downloadTask.taskDescription.flatMap(UInt64.init)
        else { return }
        var headers: [String: String] = [:]
        for (name, value) in response.allHeaderFields { headers["\(name)"] = "\(value)" }
        try? inbox.store(location, of: download, status: response.statusCode, headers: headers)
    }

    #if os(iOS)
        public func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
            allDelivered()
        }
    #endif
}
