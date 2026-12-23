import LdmKit
import SwiftUI

/// Map of a file: filled squares are there, framed ones have a connection.
struct PartMapView: View {
    private static let gap = 2.0
    /// Leaves room for the frame of a connection.
    private static let margin = 2.0

    let map: PartMap
    @State private var width = 0.0
    @State private var pointed: Int?
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.layoutDirection) private var direction

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Canvas { context, _ in draw(in: context) }
                .frame(height: height)
                .onGeometryChange(for: Double.self) {
                    Double($0.size.width)
                } action: {
                    width = $0
                }
                .contentShape(.rect)
                .onContinuousHover { phase in
                    if case .active(let location) = phase { pointed = cell(at: location) } else { pointed = nil }
                }
                .onTapGesture { location in
                    let cell = cell(at: location)
                    pointed = cell == pointed ? nil : cell
                }
                .stepping(row: PartMap.columns(for: width)) { step in
                    pointed = min(max((pointed ?? -1) + step, 0), map.cells.count - 1)
                }
                .accessibilityElement()
                .accessibilityLabel("Map of the file")
                .accessibilityValue(map.description)
            MapLegend(map: map)
            if let text = pointed.flatMap(readout) ?? map.connectionSummary {
                Text(text).font(.caption).monospacedDigit().foregroundStyle(.secondary).lineLimit(2)
            }
        }
    }

    private func readout(at cell: Int) -> String? {
        map.cells.indices.contains(cell) ? map.readout(at: cell).spoken : nil
    }

    private var pitch: Double {
        max((width - 2 * Self.margin + Self.gap) / Double(PartMap.columns(for: width)), 1)
    }

    private var height: Double {
        width > 0 ? Double(map.rows(for: width)) * pitch - Self.gap + 2 * Self.margin : 80
    }

    private func square(_ cell: Int) -> CGRect {
        let columns = PartMap.columns(for: width)
        let column = direction == .rightToLeft ? columns - 1 - cell % columns : cell % columns
        return CGRect(
            x: Self.margin + Double(column) * pitch, y: Self.margin + Double(cell / columns) * pitch,
            width: pitch - Self.gap, height: pitch - Self.gap)
    }

    private func cell(at location: CGPoint) -> Int? {
        let columns = PartMap.columns(for: width)
        let column = Int((location.x - Self.margin) / pitch)
        guard location.x >= 0, location.y >= 0, column < columns else { return nil }
        let cell = Int((location.y - Self.margin) / pitch) * columns
        let index = cell + (direction == .rightToLeft ? columns - 1 - column : column)
        return map.cells.indices.contains(index) ? index : nil
    }

    private func draw(in context: GraphicsContext) {
        let radius = min(pitch / 5, 4)
        // Squares with the same colour are one shape, which is a lot quicker.
        var shapes: [UInt8: Path] = [:]
        for (cell, percent) in map.cells.enumerated() {
            // Eight shades are enough to see that something is arriving.
            let shade = percent == 0 || percent == 100 ? percent : max(percent / 12 * 12, 12)
            shapes[shade, default: Path()].addRoundedRect(
                in: square(cell), cornerSize: CGSize(width: radius, height: radius))
        }
        for (shade, shape) in shapes {
            context.fill(shape, with: .color(Theme.track(contrast)))
            if shade > 0 {
                let opacity = shade == 100 ? 1 : 0.25 + Double(shade) / 100 * 0.45
                context.fill(shape, with: .color(Theme.received.opacity(opacity)))
            }
        }
        for cell in map.marks {
            context.stroke(frame(of: cell, radius: radius), with: .color(.primary), lineWidth: 2)
        }
        if let pointed, map.cells.indices.contains(pointed) {
            context.stroke(frame(of: pointed, radius: radius), with: .color(.secondary), lineWidth: 2)
        }
    }

    private func frame(of cell: Int, radius: Double) -> Path {
        Path(roundedRect: square(cell).insetBy(dx: -1, dy: -1), cornerRadius: radius + 1)
    }
}

private struct MapLegend: View {
    let map: PartMap
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 16) { items }
            VStack(alignment: .leading, spacing: 4) { items }
        }
        .font(.caption)
        .foregroundStyle(.secondary)
        .accessibilityHidden(true)
    }

    @ViewBuilder private var items: some View {
        item("There", fill: Theme.received)
        if map.hasParts { item("In part", fill: Theme.received.opacity(0.45)) }
        item("Missing", fill: Theme.track(contrast))
        if !map.marks.isEmpty { item("Connection", fill: .clear, frame: .primary) }
    }

    private func item(_ title: LocalizedStringKey, fill: Color, frame: Color = .clear) -> some View {
        HStack(spacing: 5) {
            RoundedRectangle(cornerRadius: 2)
                .fill(fill)
                .strokeBorder(frame, lineWidth: 2)
                .frame(width: 11, height: 11)
            Text(title)
        }
        .fixedSize()
    }
}
