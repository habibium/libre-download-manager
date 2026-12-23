import LdmKit
import SwiftUI

/// The speed of everything with a small graph of the last minute.
struct TotalSpeed: View {
    let downloads: DownloadsModel
    @Environment(\.dynamicTypeSize) private var typeSize

    private var speed: String {
        let (statistics, work) = (downloads.statistics, downloads.workload)
        return work.running == 0 && work.seeding > 0
            ? "\(Format.speed(statistics.uploadSpeed)) sent" : Format.speed(statistics.speed)
    }

    var body: some View {
        let statistics = downloads.statistics
        HStack(spacing: 16) {
            VStack(alignment: .leading, spacing: 1) {
                Text(speed)
                    .font(.title3.weight(.semibold))
                    .monospacedDigit()
                Text(downloads.workload.summary(speed: statistics.speed))
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if !typeSize.isAccessibilitySize {
                Sparkline(received: statistics.speedHistory, sent: statistics.uploadHistory)
                    .frame(maxWidth: .infinity)
                    .frame(height: 34)
            }
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("All downloads: \(speed), \(downloads.workload.summary(speed: statistics.speed))")
        .accessibilityHint("Shows statistics")
    }
}

/// A line without axes, for a number next to it.
private struct Sparkline: View {
    private static let seconds = 60

    let received: [UInt64]
    let sent: [UInt64]
    @Environment(\.colorScheme) private var scheme
    @Environment(\.layoutDirection) private var direction

    var body: some View {
        Canvas { context, size in
            var context = context
            if direction == .rightToLeft {
                context.translateBy(x: size.width, y: 0)
                context.scaleBy(x: -1, y: 1)
            }
            let highest = max(received.suffix(Self.seconds).max() ?? 0, sent.suffix(Self.seconds).max() ?? 0, 1)
            let points = points(received, highest, size)
            if let first = points.first, let last = points.last {
                var area = Path()
                area.addLines(
                    [CGPoint(x: first.x, y: size.height)] + points + [CGPoint(x: last.x, y: size.height)])
                context.fill(area, with: .color(Theme.received.opacity(0.16)))
            }
            if sent.contains(where: { $0 > 0 }) {
                let line = line(self.points(sent, highest, size))
                context.stroke(line, with: .color(Theme.sent(in: scheme)), lineWidth: 1.5)
            }
            context.stroke(line(points), with: .color(Theme.received), lineWidth: 1.5)
        }
        .accessibilityHidden(true)
    }

    private func points(_ speeds: [UInt64], _ highest: UInt64, _ size: CGSize) -> [CGPoint] {
        let visible = speeds.suffix(Self.seconds)
        let step = size.width / Double(Self.seconds - 1)
        return visible.enumerated().map { index, speed in
            CGPoint(
                x: size.width - Double(visible.count - 1 - index) * step,
                y: size.height - 1 - Double(speed) / Double(highest) * (size.height - 2))
        }
    }

    private func line(_ points: [CGPoint]) -> Path {
        var path = Path()
        path.addLines(points)
        return path
    }
}
