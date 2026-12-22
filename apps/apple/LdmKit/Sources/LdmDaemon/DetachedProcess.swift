import Foundation

#if canImport(Darwin)
    import Darwin
#elseif canImport(Glibc)
    import Glibc
#elseif canImport(Musl)
    import Musl
#endif

/// A program in a session of its own, which neither the end of this app nor its terminal reaches.
/// `Process` cannot do that. Belongs to a single thread.
final class DetachedProcess {
    let id: pid_t
    private var hasEnded = false

    /// `log` receives standard error and is only readable by the user.
    init(_ program: URL, arguments: [String], environment: [String: String], log: String) throws(DaemonError) {
        #if canImport(Darwin)
            var files: posix_spawn_file_actions_t?
            var attributes: posix_spawnattr_t?
            // The rest of the app's files stay closed to it.
            let detaching = POSIX_SPAWN_SETSID | POSIX_SPAWN_CLOEXEC_DEFAULT
        #else
            var files = posix_spawn_file_actions_t()
            var attributes = posix_spawnattr_t()
            // POSIX_SPAWN_SETSID, which glibc only shows to C.
            let detaching: Int32 = 0x80
        #endif
        posix_spawn_file_actions_init(&files)
        posix_spawnattr_init(&attributes)
        defer {
            posix_spawn_file_actions_destroy(&files)
            posix_spawnattr_destroy(&attributes)
        }
        // The threads of an app block signals, and a program inherits that. It has to notice when
        // the user logs out.
        var none = sigset_t()
        var all = sigset_t()
        sigemptyset(&none)
        sigfillset(&all)
        posix_spawnattr_setsigmask(&attributes, &none)
        posix_spawnattr_setsigdefault(&attributes, &all)
        let signals = Int32(POSIX_SPAWN_SETSIGMASK) | Int32(POSIX_SPAWN_SETSIGDEF)
        posix_spawnattr_setflags(&attributes, Int16(detaching | signals))
        posix_spawn_file_actions_addopen(&files, 0, "/dev/null", O_RDONLY, 0)
        posix_spawn_file_actions_addopen(&files, 1, "/dev/null", O_WRONLY, 0)
        posix_spawn_file_actions_addopen(&files, 2, log, O_WRONLY | O_CREAT | O_TRUNC, 0o600)
        #if canImport(Darwin)
            // Otherwise it could keep a disk image from being ejected.
            posix_spawn_file_actions_addchdir_np(&files, "/")
        #endif

        var id: pid_t = 0
        let words = ([program.path] + arguments).map { strdup($0) } + [nil]
        let variables = environment.map { strdup("\($0)=\($1)") } + [nil]
        defer { for text in words + variables { free(text) } }
        let code = posix_spawn(&id, program.path, &files, &attributes, words, variables)
        guard code == 0 else { throw .cannotStart("\(program.path): \(String(cString: strerror(code)))") }
        self.id = id
    }

    var isRunning: Bool {
        if !hasEnded { hasEnded = waitpid(id, nil, WNOHANG) != 0 }
        return !hasEnded
    }

    func terminate() {
        if isRunning { kill(id, SIGKILL) }
    }

    /// Lets the system forget the process if it ends before this app does.
    deinit {
        if hasEnded { return }
        let id = id
        let reaper = Thread { waitpid(id, nil, 0) }
        reaper.stackSize = 64 * 1024
        reaper.start()
    }
}
