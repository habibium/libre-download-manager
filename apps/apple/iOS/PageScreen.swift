import LdmKit
import SwiftUI

/// The links on a page, to choose from.
struct PageScreen: View {
    @Bindable var form: PageForm
    /// Receives what was added, the newest last.
    let done: @MainActor ([DownloadID]) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                Section {
                    PageAddressRow(form: form)
                } footer: {
                    if form.progress == .idle { Text("Lists the files, pictures and videos that a web page leads to") }
                }
                if form.progress == .ready { chooser }
            }
            .disabled(form.isBusy)
            .navigationTitle("Links on a Page")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel", role: .cancel) {
                        form.abandon()
                        dismiss()
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(form.isBusy ? form.adder.progress ?? "Adding…" : addLabel, action: submit)
                        .monospacedDigit()
                        .disabled(!form.canSubmit)
                }
            }
            .interactiveDismissDisabled(form.isBusy)
            .modifier(KnownLinksAlert(adder: form.adder))
        }
    }

    private var addLabel: String { form.chosen.isEmpty ? "Add" : "Add \(form.chosen.count)" }

    @ViewBuilder private var chooser: some View {
        Section {
            LabeledContent("Folder") {
                TextField("Folder", text: $form.folder, prompt: Text("None"))
                    .multilineTextAlignment(.trailing)
                    .autocorrectionDisabled()
            }
        } footer: {
            Text("A new folder for everything from this page")
        }
        Section {
            PageFilterPicker(form: form)
            HStack {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
                TextField("Search", text: $form.search, prompt: Text("Search")).autocorrectionDisabled()
            }
            ForEach(form.visible) { PageLinkRow(row: $0, form: form) }
            if form.visible.isEmpty { Text("Nothing found").foregroundStyle(.secondary) }
        } header: {
            HStack {
                Text(form.summary).monospacedDigit()
                Spacer()
                ChooseAllButtons(choose: form.chooseVisible)
            }
            .textCase(nil)
        }
    }

    private func submit() {
        Task {
            let result = await form.submit()
            if result.isDone || !result.added.isEmpty { done(result.added) }
            if result.isDone { dismiss() }
        }
    }
}
