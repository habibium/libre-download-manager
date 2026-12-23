import Foundation
import Observation

/// A torrent in the add dialog, with its files to choose from.
@MainActor
@Observable
public final class TorrentDraft: Identifiable {
    public enum Progress: Equatable {
        case looking
        /// The engine may still manage to add it.
        case failed(String)
        case ready
    }

    public nonisolated let source: TorrentSource
    public private(set) var name: String
    public private(set) var progress = Progress.looking
    public var files = FileTree([])

    public nonisolated var id: TorrentSource { source }

    init(source: TorrentSource, name: String) {
        self.source = source
        self.name = name
    }

    func inspect(with engine: any Engine) async {
        do throws(EngineError) {
            let preview = try await engine.inspect(source)
            if !preview.name.isEmpty { name = preview.name }
            files = FileTree(preview.files)
            progress = .ready
        } catch {
            progress = .failed(error.message)
        }
    }

    /// What there is to say below the name.
    public var summary: String {
        switch progress {
        case .looking: "Looking for the files…"
        case .failed(let message): message
        case .ready: hasNothingChosen ? "Choose at least one file" : files.summary
        }
    }

    /// Not while its files are unknown.
    public var hasNothingChosen: Bool { progress == .ready && !files.isEmpty && files.chosen.isEmpty }

    /// Adds link or content and the chosen files to `options`.
    func request(_ options: AddRequest) -> AddRequest {
        var request = options
        switch source {
        case .magnet(let link): request.url = link
        case .file(let content): request.torrent = content
        }
        let chosen = files.chosen
        if chosen.count < files.count { request.files = chosen }
        return request
    }
}
