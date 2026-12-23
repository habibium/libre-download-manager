import LdmKit
import SwiftUI

/// A number with its meaning below.
struct Figure: Identifiable {
    enum Key {
        case received
        case sent
    }

    let title: String
    let value: String
    /// Which line of the chart it belongs to.
    var key: Key?
    var id: String { title }
}

/// In a row, in pairs or one below the other, whatever there is room for.
struct Figures: View {
    let figures: [Figure]

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .top, spacing: 20) {
                ForEach(figures) { FigureView(figure: $0) }
            }
            Grid(alignment: .topLeading, horizontalSpacing: 20, verticalSpacing: 10) {
                ForEach(0..<(figures.count + 1) / 2, id: \.self) { row in
                    GridRow {
                        ForEach(figures.dropFirst(row * 2).prefix(2)) { FigureView(figure: $0) }
                    }
                }
            }
            VStack(alignment: .leading, spacing: 10) {
                ForEach(figures) { FigureView(figure: $0) }
            }
        }
    }
}

private struct FigureView: View {
    let figure: Figure
    @Environment(\.colorScheme) private var scheme
    /// Room for most values, so that nothing jumps when they change.
    @ScaledMetric(relativeTo: .headline) private var width = 76.0

    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(figure.value).font(.headline).monospacedDigit().fixedSize()
            HStack(spacing: 5) {
                if let key = figure.key {
                    Capsule()
                        .fill(key == .received ? Theme.received : Theme.sent(in: scheme))
                        .frame(width: 10, height: 3)
                }
                Text(figure.title).font(.caption).foregroundStyle(.secondary).fixedSize()
            }
        }
        .frame(minWidth: width, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}
