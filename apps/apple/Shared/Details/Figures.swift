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

struct Figures: View {
    let figures: [Figure]
    @Environment(\.colorScheme) private var scheme
    @ScaledMetric(relativeTo: .headline) private var width = 92.0

    var body: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: width), alignment: .leading)], alignment: .leading, spacing: 10)
        {
            ForEach(figures) { figure in
                VStack(alignment: .leading, spacing: 1) {
                    Text(figure.value).font(.headline).monospacedDigit().fixedSize()
                    HStack(spacing: 5) {
                        if let key = figure.key {
                            Capsule()
                                .fill(key == .received ? Theme.received : Theme.sent(in: scheme))
                                .frame(width: 10, height: 3)
                        }
                        Text(figure.title).font(.caption).foregroundStyle(.secondary)
                    }
                }
                .accessibilityElement(children: .combine)
            }
        }
    }
}
