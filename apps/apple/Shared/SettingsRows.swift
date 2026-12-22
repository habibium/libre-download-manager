import LdmKit
import SwiftUI

/// The numbers among the engine's settings.
struct EngineNumberRows: View {
    let editor: SettingsEditor

    var body: some View {
        row(
            "Simultaneous downloads", "Further downloads wait in the queue", editor.values.maxConcurrent,
            in: EngineSettings.concurrentRange, set: editor.setMaxConcurrent)
        row(
            "Connections per download", "More can be faster, but some servers allow only a few",
            editor.values.connections, in: EngineSettings.connectionRange, set: editor.setConnections)
        row(
            "Retries", "Attempts without progress before a download fails", editor.values.maxRetries,
            in: EngineSettings.retryRange, set: editor.setMaxRetries)
    }

    private func row(
        _ title: LocalizedStringKey, _ explanation: LocalizedStringKey, _ value: Int, in range: ClosedRange<Int>,
        set: @escaping @MainActor (Int) -> Void
    ) -> some View {
        NumberRow(value: Binding(get: { value }, set: { @MainActor in set($0) }), range: range) {
            Text(title)
            Text(explanation)
        }
    }
}

/// A whole number to step through, on the Mac also to type.
struct NumberRow<Label: View>: View {
    @Binding var value: Int
    let range: ClosedRange<Int>
    @ViewBuilder let label: Label

    var body: some View {
        #if os(iOS)
            Stepper(value: $value, in: range) {
                LabeledContent {
                    Text(value, format: .number)
                } label: {
                    label
                }
            }
        #else
            // Only floating-point numbers can be typed into a stepper.
            Stepper(
                value: Binding(get: { @MainActor in Double(value) }, set: { @MainActor in value = Int($0) }),
                in: Double(range.lowerBound)...Double(range.upperBound), format: .number.precision(.fractionLength(0))
            ) {
                label
            }
        #endif
    }
}

extension View {
    /// Shows changes made elsewhere, and saves the last ones made here when the view closes.
    func followsSettings(of downloads: DownloadsModel, in editor: SettingsEditor) -> some View {
        modifier(SettingsFollower(downloads: downloads, editor: editor))
    }
}

private struct SettingsFollower: ViewModifier {
    let downloads: DownloadsModel
    @Bindable var editor: SettingsEditor

    func body(content: Content) -> some View {
        content
            .onChange(of: downloads.settings) { _, settings in
                if let settings { editor.follow(settings) }
            }
            .onDisappear {
                editor.applyLimit()
                Task { await editor.flush() }
            }
            .alert(editor.error ?? "", isPresented: $editor.error.isPresent) {
                Button("OK") {}
            }
    }
}
