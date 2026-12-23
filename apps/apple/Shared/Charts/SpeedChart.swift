import Accessibility
import Charts
import LdmKit
import SwiftUI

/// Speed over the last minutes. Straight lines, no animation: anything else would invent speeds.
struct SpeedChart: View {
    let graph: SpeedGraph
    /// Seconds from now, as a decimal number because that is what the axis has.
    @State private var pointed: Double?
    @Environment(\.colorScheme) private var scheme
    @ScaledMetric(relativeTo: .caption) private var height = 150.0

    private var second: Int? { pointed.map { min(max(Int($0.rounded()), 1 - graph.seconds), 0) } }

    var body: some View {
        Chart {
            received
            sent
            limit
            readout
        }
        .chartXScale(domain: Double(1 - graph.seconds)...0)
        .chartYScale(domain: 0...Double(graph.scale.top))
        .chartXAxis { timeAxis }
        .chartYAxis { speedAxis }
        .chartLegend(.hidden)
        .pointing($pointed)
        .stepping { step in pointed = Double(min(max((second ?? 0) + step, 1 - graph.seconds), 0)) }
        // The label of the limit is above the line, which can be the upper edge.
        .padding(.top, graph.limit == nil ? 0 : 12)
        .frame(height: height)
        .transaction { $0.animation = nil }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Speed")
        .accessibilityValue(graph.description)
        .accessibilityChartDescriptor(SpeedDescriptor(graph: graph))
    }

    @ChartContentBuilder private var received: some ChartContent {
        ForEach(graph.received) { sample in
            AreaMark(x: .value("Time", Double(sample.second)), y: .value("Received", Double(sample.speed)))
                .foregroundStyle(Theme.received.opacity(0.16))
        }
        ForEach(graph.received) { sample in
            LineMark(
                x: .value("Time", Double(sample.second)), y: .value("Received", Double(sample.speed)),
                series: .value("Direction", "Received")
            )
            .foregroundStyle(Theme.received)
        }
    }

    @ChartContentBuilder private var sent: some ChartContent {
        ForEach(graph.sent) { sample in
            LineMark(
                x: .value("Time", Double(sample.second)), y: .value("Sent", Double(sample.speed)),
                series: .value("Direction", "Sent")
            )
            .foregroundStyle(Theme.sent(in: scheme))
        }
    }

    @ChartContentBuilder private var limit: some ChartContent {
        if let limit = graph.limit {
            RuleMark(y: .value("Limit", Double(limit)))
                .lineStyle(StrokeStyle(lineWidth: 1, dash: [4, 4]))
                .foregroundStyle(Color.secondary)
                .annotation(position: .top, alignment: .leading, spacing: 1) {
                    Text("Limit \(AxisScale.label(limit))/s").font(.caption2).foregroundStyle(.secondary)
                }
        }
    }

    @ChartContentBuilder private var readout: some ChartContent {
        if let second {
            RuleMark(x: .value("Time", Double(second)))
                .lineStyle(StrokeStyle(lineWidth: 1))
                .foregroundStyle(Color.secondary)
                .annotation(
                    position: .top, spacing: 0,
                    overflowResolution: AnnotationOverflowResolution(x: .fit(to: .chart), y: .disabled)
                ) {
                    ReadoutBubble(readout: graph.readout(at: second))
                }
            if let sample = graph.sample(graph.received, at: second) {
                PointMark(x: .value("Time", Double(second)), y: .value("Received", Double(sample.speed)))
                    .foregroundStyle(Theme.received)
            }
            if let sample = graph.sample(graph.sent, at: second) {
                PointMark(x: .value("Time", Double(second)), y: .value("Sent", Double(sample.speed)))
                    .foregroundStyle(Theme.sent(in: scheme))
            }
        }
    }

    private var timeAxis: some AxisContent {
        AxisMarks(values: [Double(1 - graph.seconds), 0]) { value in
            AxisValueLabel(anchor: value.index == 0 ? .topLeading : .topTrailing) {
                Text(value.index == 0 ? graph.startLabel : graph.endLabel)
            }
        }
    }

    private var speedAxis: some AxisContent {
        AxisMarks(position: .trailing, values: [0] + graph.scale.lines.map { Double($0) }) { value in
            AxisGridLine()
            AxisValueLabel {
                if let speed = value.as(Double.self), speed > 0 {
                    Text(AxisScale.label(UInt64(speed)) + "/s")
                }
            }
        }
    }
}

struct ReadoutBubble: View {
    let readout: Readout

    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(readout.title).foregroundStyle(.secondary)
            ForEach(readout.rows.indices, id: \.self) { index in
                let row = readout.rows[index]
                Text("\(Text(row.value).fontWeight(.semibold)) \(row.label)").monospacedDigit()
            }
        }
        .font(.caption)
        .lineLimit(1)
        .fixedSize()
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .background(.regularMaterial, in: .rect(cornerRadius: 6))
    }
}

extension View {
    /// Sets `value` to the place of the pointer, or of a finger on a phone.
    func pointing<Value: Plottable>(_ value: Binding<Value?>) -> some View {
        #if os(macOS)
            chartOverlay { chart in
                GeometryReader { geometry in
                    Rectangle()
                        .fill(.clear)
                        .contentShape(.rect)
                        .onContinuousHover { phase in
                            guard case .active(let location) = phase, let plot = chart.plotFrame else {
                                value.wrappedValue = nil
                                return
                            }
                            value.wrappedValue = chart.value(atX: location.x - geometry[plot].minX, as: Value.self)
                        }
                }
            }
        #else
            chartXSelection(value: value)
        #endif
    }
}

extension View {
    /// The exact values without a pointer, for those who use the keyboard to reach everything.
    func stepping(row: Int = 0, _ step: @escaping @MainActor (Int) -> Void) -> some View {
        focusable(interactions: .activate)
            .onKeyPress(keys: [.leftArrow, .rightArrow, .upArrow, .downArrow]) { press in
                switch press.key {
                case .leftArrow: step(-1)
                case .rightArrow: step(1)
                case .upArrow where row > 0: step(-row)
                case .downArrow where row > 0: step(row)
                default: return .ignored
                }
                return .handled
            }
    }
}

/// Lets VoiceOver play the graph as sound.
private struct SpeedDescriptor: AXChartDescriptorRepresentable {
    let graph: SpeedGraph

    func makeChartDescriptor() -> AXChartDescriptor {
        let time = AXNumericDataAxisDescriptor(
            title: "Time", range: Double(1 - graph.seconds)...0, gridlinePositions: []
        ) { second in
            graph.readout(at: Int(second)).title
        }
        let speed = AXNumericDataAxisDescriptor(
            title: "Speed", range: 0...Double(graph.scale.top), gridlinePositions: graph.scale.lines.map { Double($0) }
        ) { speed in
            Format.speed(UInt64(max(speed, 0)))
        }
        var series = [Self.series("Received", graph.received)]
        if !graph.sent.isEmpty { series.append(Self.series("Sent", graph.sent)) }
        return AXChartDescriptor(
            title: "Speed", summary: graph.description, xAxis: time, yAxis: speed, additionalAxes: [], series: series)
    }

    private static func series(_ name: String, _ samples: [SpeedGraph.Sample]) -> AXDataSeriesDescriptor {
        AXDataSeriesDescriptor(
            name: name, isContinuous: true,
            dataPoints: samples.map { AXDataPoint(x: Double($0.second), y: Double($0.speed)) })
    }
}
