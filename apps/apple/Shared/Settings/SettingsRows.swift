import LdmKit
import SwiftUI

/// A whole number to step through, on the Mac also to type.
struct NumberRow<Label: View>: View {
    @Binding var value: Int
    let range: ClosedRange<Int>
    var step = 1
    @ViewBuilder let label: Label

    var body: some View {
        #if os(iOS)
            Stepper(value: $value, in: range, step: step) {
                LabeledContent {
                    Text(value, format: .number)
                } label: {
                    label
                }
            }
        #else
            Stepper(
                value: $value.floating, in: Double(range.lowerBound)...Double(range.upperBound),
                step: Double(step), format: .number.precision(.fractionLength(0))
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

/// Text that counts only once it is complete, because each change would have an effect at once.
struct CommittedField<Label: View>: View {
    /// What is in use.
    let value: String
    var prompt = ""
    /// Returns what to show if it does not accept the text.
    let commit: @MainActor (String) -> String?
    @ViewBuilder let label: Label
    @State private var text = ""
    @FocusState private var isEditing: Bool

    var body: some View {
        LabeledContent {
            TextField(text: $text, prompt: Text(verbatim: prompt)) { label }
                .labelsHidden()
                .multilineTextAlignment(.trailing)
                .autocorrectionDisabled()
                .focused($isEditing)
                .onSubmit(apply)
        } label: {
            label
        }
        .onChange(of: value, initial: true) { text = value }
        .onChange(of: isEditing) { if !isEditing { apply() } }
        .onDisappear(perform: apply)
    }

    private func apply() {
        if text != value, let shown = commit(text) { text = shown }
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
                editor.applyFields()
                Task { await editor.flush() }
            }
            .alert(editor.error ?? "", isPresented: $editor.error.isPresent) {
                Button("OK") {}
            }
    }
}
