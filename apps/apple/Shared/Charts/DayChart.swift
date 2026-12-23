import Accessibility
import Charts
import LdmKit
import SwiftUI

/// One bar for each day.
struct DayChart: View {
    let graph: DayGraph
    @State private var pointed: Date?
    @ScaledMetric(relativeTo: .caption) private var height = 160.0

    private var day: DayGraph.Day? { pointed.flatMap(graph.day) }

    var body: some View {
        Chart {
            ForEach(graph.days) { day in
                BarMark(
                    x: .value("Day", day.date, unit: .day), y: .value("Downloaded", Double(day.downloaded)),
                    width: .ratio(0.7)
                )
                .cornerRadius(3)
                .foregroundStyle(Theme.received)
                .opacity(self.day.map { $0.id == day.id } ?? true ? 1 : 0.45)
            }
            readout
        }
        .chartYScale(domain: 0...Double(graph.scale.top))
        .chartXAxis { dayAxis }
        .chartYAxis { sizeAxis }
        .chartLegend(.hidden)
        .pointing($pointed)
        .frame(height: height)
        .transaction { $0.animation = nil }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Downloaded each day")
        .accessibilityValue(graph.description)
        .accessibilityChartDescriptor(DayDescriptor(graph: graph))
    }

    @ChartContentBuilder private var readout: some ChartContent {
        if let day {
            RuleMark(x: .value("Day", day.date, unit: .day))
                .foregroundStyle(Color.clear)
                .annotation(
                    position: .top, spacing: 0,
                    overflowResolution: AnnotationOverflowResolution(x: .fit(to: .chart), y: .disabled)
                ) {
                    ReadoutBubble(readout: graph.readout(of: day))
                }
        }
    }

    private var dayAxis: some AxisContent {
        AxisMarks(values: graph.labelledDates) { value in
            AxisValueLabel(centered: true) {
                if let date = value.as(Date.self) { Text(graph.shortName(of: date)) }
            }
        }
    }

    private var sizeAxis: some AxisContent {
        AxisMarks(position: .trailing, values: [0] + graph.scale.lines.map(Double.init)) { value in
            AxisGridLine()
            AxisValueLabel {
                if let size = value.as(Double.self), size > 0 { Text(AxisScale.label(UInt64(size))) }
            }
        }
    }
}

private struct DayDescriptor: AXChartDescriptorRepresentable {
    let graph: DayGraph

    func makeChartDescriptor() -> AXChartDescriptor {
        let names = graph.days.map { graph.name(of: $0.date) }
        let size = AXNumericDataAxisDescriptor(
            title: "Downloaded", range: 0...Double(graph.scale.top),
            gridlinePositions: graph.scale.lines.map(Double.init)
        ) { size in
            Format.size(UInt64(max(size, 0)))
        }
        let bars = AXDataSeriesDescriptor(
            name: "Downloaded", isContinuous: false,
            dataPoints: zip(names, graph.days).map { AXDataPoint(x: $0, y: Double($1.downloaded)) })
        return AXChartDescriptor(
            title: "Downloaded each day", summary: graph.description,
            xAxis: AXCategoricalDataAxisDescriptor(title: "Day", categoryOrder: names), yAxis: size,
            additionalAxes: [], series: [bars])
    }
}
