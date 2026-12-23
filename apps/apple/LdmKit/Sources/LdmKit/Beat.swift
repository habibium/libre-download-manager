/// Whatever changes all the time does so at the same moments, twice a second, and costs one frame together.
enum Beat {
    static let interval = Duration.milliseconds(500)
    private static let start = ContinuousClock.now

    /// Waits for the first beat after `pause`.
    static func next(after pause: Duration = .zero) async {
        let passed = (ContinuousClock.now - start + pause) / interval
        try? await Task.sleep(until: start + interval * (passed.rounded(.down) + 1), clock: .continuous)
    }
}
