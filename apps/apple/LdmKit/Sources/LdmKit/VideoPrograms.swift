import Observation

/// The programs that fetch videos: what is there, and getting what is missing.
@MainActor
@Observable
public final class VideoPrograms {
    @ObservationIgnored var pause = Duration.seconds(1)

    public private(set) var tools: MediaTools?
    /// Why the last attempt failed.
    public private(set) var error: String?
    @ObservationIgnored private let engine: any Engine

    public init(engine: any Engine) {
        self.engine = engine
    }

    /// Also follows what somebody else has started.
    public func load() async {
        await update { engine throws(EngineError) in try await engine.mediaTools() }
    }

    /// Gets what is missing or old, and returns when that is over.
    public func install() async {
        await update { engine throws(EngineError) in try await engine.installMediaTools() }
    }

    public func remove() async {
        await update { engine throws(EngineError) in try await engine.removeMediaTools() }
    }

    private func update(_ call: (any Engine) async throws(EngineError) -> MediaTools) async {
        do throws(EngineError) {
            show(try await call(engine))
            while tools?.progress != nil, !Task.isCancelled {
                try? await Task.sleep(for: pause)
                show(try await engine.mediaTools())
            }
        } catch {
            self.error = error.message
        }
    }

    private func show(_ new: MediaTools) {
        if new != tools { tools = new }
        if new.error.map(Format.sentence) != error { error = new.error.map(Format.sentence) }
    }
}
