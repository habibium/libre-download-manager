import LdmKit
import SwiftUI

/// How many downloads run, and how patient they are.
struct QueueRows: View {
    @Bindable var editor: SettingsEditor

    var body: some View {
        NumberRow(value: $editor.maxConcurrent, range: EngineSettings.concurrentRange) {
            Text("Simultaneous downloads")
            Text("Further downloads wait in the queue")
        }
        NumberRow(value: $editor.connections, range: EngineSettings.connectionRange) {
            Text("Connections per download")
            Text("More can be faster, but some servers allow only a few")
        }
        NumberRow(value: $editor.maxRetries, range: EngineSettings.retryRange) {
            Text("Attempts")
            Text("Without progress before a download fails")
        }
    }
}

struct UnpackRows: View {
    @Bindable var editor: SettingsEditor

    var body: some View {
        Toggle(isOn: $editor.unpacks) {
            Text("Unpack finished archives")
            Text("Their content goes into a folder next to them")
        }
        if editor.unpacks {
            Toggle("Delete archives that have been unpacked", isOn: $editor.deletesUnpacked)
        }
    }
}

struct SpeedSettings: View {
    @Bindable var editor: SettingsEditor

    var body: some View {
        Section {
            SpeedLimitRows(title: "Limit download speed", limit: $editor.limit, commit: editor.applyLimits)
        } footer: {
            Text("Applies to all downloads together")
        }
        Section {
            Toggle(isOn: $editor.slowNow) {
                Text("Slow mode")
                Text("Leaves room for everything else that uses the connection")
            }
            SpeedRow(title: "Speed in slow mode", limit: $editor.slowLimit, commit: editor.applyLimits)
            TimeWindowRows(
                title: "Turn on by the clock", explanation: "Slow mode is on during these hours",
                window: $editor.slowHours)
        }
        Section {
            TimeWindowRows(
                title: "Download only at certain hours", explanation: "Outside of these, downloads wait",
                window: $editor.downloadHours)
        } footer: {
            #if os(iOS)
                Text("Counts while this app is open. The system goes on with running downloads at any hour")
            #endif
        }
    }
}

struct TimeWindowRows: View {
    let title: LocalizedStringKey
    let explanation: LocalizedStringKey
    @Binding var window: TimeWindow

    var body: some View {
        Toggle(isOn: $window.isOn) {
            Text(title)
            Text(explanation)
        }
        if window.isOn {
            DatePicker("From", selection: $window.fromDate, displayedComponents: .hourAndMinute)
            DatePicker(selection: $window.toDate, displayedComponents: .hourAndMinute) {
                Text("To")
                if let hint = window.hint { Text(hint) }
            }
            DayRow(window: $window)
        }
    }
}

private struct DayRow: View {
    @Binding var window: TimeWindow

    var body: some View {
        ViewThatFits(in: .horizontal) {
            LabeledContent("Days") { days(TimeWindow.weekdays()) }
            VStack(alignment: .leading, spacing: 8) {
                Text("Days")
                days(TimeWindow.weekdays())
            }
            VStack(alignment: .leading, spacing: 8) {
                Text("Days")
                days(Array(TimeWindow.weekdays().prefix(4)))
                days(Array(TimeWindow.weekdays().suffix(3)))
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Days")
    }

    private func days(_ weekdays: [Int]) -> some View {
        HStack(spacing: 6) { ForEach(weekdays, id: \.self) { DayButton(weekday: $0, window: $window) } }
    }
}

/// Shape and colour tell together whether a day counts.
private struct DayButton: View {
    let weekday: Int
    @Binding var window: TimeWindow
    @ScaledMetric(relativeTo: .body) private var size = Self.usual

    #if os(macOS)
        private static let usual = 26.0
    #else
        private static let usual = 34.0
    #endif

    var body: some View {
        let isOn = window[weekday: weekday]
        let symbols = Calendar.current
        Button {
            window[weekday: weekday].toggle()
        } label: {
            Text(symbols.veryShortStandaloneWeekdaySymbols[weekday - 1])
                .fontWeight(isOn ? .semibold : .regular)
                .foregroundStyle(isOn ? AnyShapeStyle(.white) : AnyShapeStyle(.secondary))
                .frame(width: size, height: size)
                .background(isOn ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.clear), in: .circle)
                .overlay { if !isOn { Circle().strokeBorder(.secondary.opacity(0.5)) } }
                .contentShape(.circle)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(symbols.standaloneWeekdaySymbols[weekday - 1])
        .accessibilityAddTraits(isOn ? [.isToggle, .isSelected] : .isToggle)
        .help(symbols.standaloneWeekdaySymbols[weekday - 1])
    }
}
