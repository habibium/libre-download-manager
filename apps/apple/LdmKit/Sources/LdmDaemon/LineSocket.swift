import Foundation

#if canImport(Darwin)
    import Darwin
#elseif canImport(Glibc)
    import Glibc
#elseif canImport(Musl)
    import Musl
#endif

/// A Unix socket that carries one message per line. Blocks, so it belongs on a thread or queue of
/// its own; only `hangUp` may be called from elsewhere.
final class LineSocket: @unchecked Sendable {
    private let descriptor: Int32
    private var received = Data()
    private var searched = 0

    init(path: String, timeout: TimeInterval?) throws(DaemonError) {
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let fits = withUnsafeMutableBytes(of: &address.sun_path) { buffer in
            // One byte has to stay zero.
            guard path.utf8.count < buffer.count else { return false }
            buffer.copyBytes(from: path.utf8)
            return true
        }
        guard fits else { throw .system(ENAMETOOLONG) }

        #if canImport(Glibc)
            descriptor = socket(AF_UNIX, Int32(SOCK_STREAM.rawValue) | Int32(SOCK_CLOEXEC.rawValue), 0)
        #elseif canImport(Musl)
            descriptor = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0)
        #else
            descriptor = socket(AF_UNIX, SOCK_STREAM, 0)
        #endif
        guard descriptor >= 0 else { throw DaemonError(errno: errno) }
        #if canImport(Darwin)
            // The engine must not inherit it, and a write to a dead engine must not end the app.
            _ = fcntl(descriptor, F_SETFD, FD_CLOEXEC)
            var yes: Int32 = 1
            setsockopt(descriptor, SOL_SOCKET, SO_NOSIGPIPE, &yes, socklen_t(MemoryLayout.size(ofValue: yes)))
        #endif
        if let timeout {
            var time = timeval()
            time.tv_sec = .init(timeout)
            time.tv_usec = .init((timeout - timeout.rounded(.down)) * 1_000_000)
            setsockopt(descriptor, SOL_SOCKET, SO_RCVTIMEO, &time, socklen_t(MemoryLayout.size(ofValue: time)))
        }
        let connected = withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                connect(descriptor, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        // From here on, `deinit` closes the socket, also after a failure.
        if connected != 0 { throw DaemonError(errno: errno) }
    }

    deinit {
        close(descriptor)
    }

    /// Ends a `receive` that is waiting on another thread.
    func hangUp() {
        _ = shutdown(descriptor, Int32(SHUT_RDWR))
    }

    func send(_ message: Data) throws(DaemonError) {
        var rest = message + [UInt8(ascii: "\n")]
        while !rest.isEmpty {
            let sent = rest.withUnsafeBytes { bytes in
                #if canImport(Darwin)
                    write(descriptor, bytes.baseAddress, bytes.count)
                #else
                    Foundation.send(descriptor, bytes.baseAddress, bytes.count, Int32(MSG_NOSIGNAL))
                #endif
            }
            if sent < 0 {
                if errno == EINTR { continue }
                throw DaemonError(errno: errno)
            }
            rest = rest.dropFirst(sent)
        }
    }

    /// The next line without its end.
    func receive() throws(DaemonError) -> Data {
        var chunk = [UInt8](repeating: 0, count: 16 * 1024)
        while true {
            if let end = received[(received.startIndex + searched)...].firstIndex(of: UInt8(ascii: "\n")) {
                defer {
                    received = Data(received[(end + 1)...])
                    searched = 0
                }
                return received[..<end]
            }
            searched = received.count
            let count = read(descriptor, &chunk, chunk.count)
            if count == 0 { throw .hungUp }
            if count < 0 {
                if errno == EINTR { continue }
                throw DaemonError(errno: errno)
            }
            received.append(contentsOf: chunk[..<count])
        }
    }
}
