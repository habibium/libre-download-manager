import Observation

/// Adds downloads one after the other, and asks about those that are in the list already.
@MainActor
@Observable
public final class Adder {
    struct Item {
        /// For messages.
        var name: String
        var request: AddRequest
        /// `nil` for a link.
        var file: TorrentDraft?
    }

    struct Outcome {
        var added: [DownloadID] = []
        var failures: [(item: Item, reason: String)] = []
    }

    public struct Question: Sendable, Equatable {
        public let title = "Already in the List"
        public let message: String
        public let again = "Download Again"
        public let skip = "Skip"
    }

    /// Set until somebody answers.
    public var question: Question?
    /// "Adding 12 of 120…"
    public private(set) var progress: String?
    /// The newest of those that were left as they are.
    public private(set) var skipped: DownloadID?
    @ObservationIgnored private var isAbandoned = false
    @ObservationIgnored private var waiting: CheckedContinuation<Bool, Never>?

    public init() {}

    /// What is not added yet stays out.
    public func abandon() {
        isAbandoned = true
        answer(again: false)
    }

    public func answer(again: Bool) {
        question = nil
        waiting?.resume(returning: again)
        waiting = nil
    }

    /// Without `asks`, what is in the list already counts as failed: for calls without a dialog in which
    /// somebody could answer.
    func add(_ items: [Item], with engine: any Engine, asks: Bool = true) async -> Outcome {
        var outcome = Outcome()
        var known: [Item] = []
        skipped = nil
        for (index, item) in items.enumerated() where !isAbandoned {
            if items.count > 1 { progress = "Adding \(index + 1) of \(items.count)…" }
            var item = item
            item.request.refusesKnown = true
            do throws(EngineError) {
                outcome.added.append(try await engine.add(item.request))
            } catch {
                if asks, case .known(let id) = error.kind {
                    known.append(item)
                    skipped = id ?? skipped
                } else {
                    outcome.failures.append((item, error.message))
                }
            }
        }
        progress = nil
        if known.isEmpty || isAbandoned { return outcome }
        guard await ask(about: known, of: items.count) else { return outcome }
        skipped = nil
        for var item in known where !isAbandoned {
            item.request.refusesKnown = false
            do throws(EngineError) {
                outcome.added.append(try await engine.add(item.request))
            } catch {
                outcome.failures.append((item, error.message))
            }
        }
        return outcome
    }

    private func ask(about known: [Item], of total: Int) async -> Bool {
        let message =
            if total == 1 {
                "“\(known[0].name)” is in the list already. Download it again?"
            } else if known.count == 1 {
                "“\(known[0].name)” is one of \(total) and in the list already. Download it again?"
            } else {
                "\(known.count) of \(total) are in the list already. Download them again?"
            }
        return await withCheckedContinuation { continuation in
            waiting = continuation
            question = Question(message: message)
        }
    }

    /// Names what failed only if there is more than one it could be about.
    static func describe(_ failures: [(name: String, reason: String)], of total: Int) -> String {
        let shown = 3
        if total == 1 { return failures[0].reason }
        var lines = ["\(failures.count) of \(total) downloads could not be added:"]
        lines += failures.prefix(shown).map { "\($0.name): \($0.reason)" }
        if failures.count > shown { lines.append("… and \(failures.count - shown) more") }
        return lines.joined(separator: "\n")
    }
}
