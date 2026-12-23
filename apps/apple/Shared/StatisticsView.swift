import LdmKit
import SwiftUI

/// All downloads together, now and in the last weeks.
struct StatisticsView: View {
    let host: any DownloadHost

    private var downloads: DownloadsModel { host.downloads }

    var body: some View {
        Form {
            SpeedOfAll(downloads: downloads)
            Days(downloads: downloads)
            SpaceSection(host: host)
            Since(downloads: downloads)
        }
        .formStyle(.grouped)
        .plainHeaders()
        .onAppear { downloads.showsStatistics = true }
        .onDisappear { downloads.showsStatistics = false }
        .accessibilityIdentifier("statistics")
    }
}

private struct SpeedOfAll: View {
    let downloads: DownloadsModel

    var body: some View {
        let statistics = downloads.statistics
        // Before the first download there is a line at zero instead of no graph at all.
        let graph = SpeedGraph(
            received: statistics.speedHistory, sent: statistics.uploadHistory,
            limit: downloads.settings?.speedLimit ?? 0, seconds: 300)
        let busy = statistics.speedHistory.filter { $0 > 0 }
        Section("Speed") {
            VStack(alignment: .leading, spacing: 14) {
                Figures(figures: figures(statistics, graph, busy))
                SpeedChart(graph: graph)
            }
            .padding(.vertical, 4)
        }
    }

    private func figures(_ statistics: Statistics, _ graph: SpeedGraph, _ busy: [UInt64]) -> [Figure] {
        var figures = [
            Figure(title: "Receiving", value: Format.speed(statistics.speed), key: graph.sent.isEmpty ? nil : .received)
        ]
        if !graph.sent.isEmpty {
            figures.append(Figure(title: "Sending", value: Format.speed(statistics.uploadSpeed), key: .sent))
        }
        // Pauses say nothing about the speed.
        if !busy.isEmpty {
            figures.append(Figure(title: "Average", value: Format.speed(busy.reduce(0, +) / UInt64(busy.count))))
            figures.append(Figure(title: "Highest", value: Format.speed(busy.max() ?? 0)))
        }
        return figures
    }
}

private struct Days: View {
    let downloads: DownloadsModel

    var body: some View {
        // Around the section, `equatable` would hide it from the form.
        Section("Downloaded Each Day") {
            DaysOfHours(hours: downloads.statistics.hours)
                // Makes days of the hours only if these have changed.
                .equatable()
                .padding(.vertical, 4)
        }
    }
}

private struct DaysOfHours: View, Equatable {
    let hours: [Traffic]

    var body: some View {
        let graph = DayGraph(hours: hours)
        let sent = graph.uploaded > 0 ? [Figure(title: "Sent in 31 days", value: Format.size(graph.uploaded))] : []
        VStack(alignment: .leading, spacing: 14) {
            Figures(
                figures: [
                    Figure(title: "Today", value: Format.size(graph.downloaded(inLast: 1))),
                    Figure(title: "7 days", value: Format.size(graph.downloaded(inLast: 7))),
                    Figure(title: "31 days", value: Format.size(graph.downloaded(inLast: 31))),
                ] + sent)
            DayChart(graph: graph)
        }
    }
}

private struct SpaceSection: View {
    let host: any DownloadHost

    var body: some View {
        let needed = host.downloads.workload.needed
        let queue = needed > 0 ? [Figure(title: "Still needed by the queue", value: Format.size(needed))] : []
        if let free = host.downloads.statistics.freeSpace {
            Section("Free Space") {
                VStack(alignment: .leading, spacing: 10) {
                    Figures(figures: [Figure(title: "Free", value: Format.size(free))] + queue)
                    if needed > 0 {
                        ProgressView(value: min(Double(needed) / Double(max(free, 1)), 1))
                            .progressViewStyle(.linear)
                            .tint(needed > free ? .red : Theme.received)
                            .accessibilityHidden(true)
                    }
                    if let shortage = host.downloads.shortage {
                        Label(shortage.description, systemImage: "exclamationmark.triangle.fill")
                            .symbolRenderingMode(.multicolor)
                        Button("Free Up Space", systemImage: Advice.Step.freeSpace.symbol, action: host.freeUpSpace)
                    }
                }
                .padding(.vertical, 4)
            }
        }
    }
}

private struct Since: View {
    let downloads: DownloadsModel

    var body: some View {
        let statistics = downloads.statistics
        Section("Since the First Start") {
            Figures(
                figures: [
                    Figure(title: "Downloaded", value: Format.size(statistics.totalDownloaded)),
                    Figure(title: "Files", value: statistics.totalFiles.formatted()),
                ]
                    + (statistics.totalUploaded > 0
                        ? [Figure(title: "Sent", value: Format.size(statistics.totalUploaded))] : [])
            )
            .padding(.vertical, 4)
        }
    }
}
