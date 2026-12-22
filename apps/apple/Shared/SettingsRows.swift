import LdmKit
import SwiftUI

/// The numbers among the engine's settings.
struct EngineNumberRows: View {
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
            Text("Retries")
            Text("Attempts without progress before a download fails")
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
            Stepper(
                value: $value.floating, in: Double(range.lowerBound)...Double(range.upperBound),
                format: .number.precision(.fractionLength(0))
            ) {
                label
            }
        #endif
    }
}

extension Int {
    /// Only floating-point numbers can be typed into a stepper.
    fileprivate var floating: Double {
        get { Double(self) }
        set { self = Int(newValue) }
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
