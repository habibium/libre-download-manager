import LdmKit
import SwiftUI

/// The links on a page, to choose from.
struct PageView: View {
    @Bindable var form: PageForm
    /// Receives what was added, the newest last.
    let done: ([DownloadID]) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            Form {
                Section {
                    PageAddressRow(form: form)
                } header: {
                    Text("Links on a Page")
                }
            }
            .formStyle(.grouped)
            .scrollDisabled(true)
            .fixedSize(horizontal: false, vertical: true)
            if form.progress == .ready { chooser }
        }
        .disabled(form.isBusy)
        .frame(width: 620, height: form.progress == .ready ? SheetHeight.atMost(620) : nil)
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
        .modifier(KnownLinksAlert(adder: form.adder))
        .followsAppearanceOfTests()
    }

    private var addLabel: String { form.chosen.isEmpty ? "Add" : "Add \(form.chosen.count)" }

    private var chooser: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                PageFilterPicker(form: form).labelsHidden().fixedSize()
                TextField("Search", text: $form.search, prompt: Text("Search")).textFieldStyle(.roundedBorder)
                ChooseAllButtons(choose: form.chooseVisible)
            }
            .padding(.horizontal, 20)
            .padding(.bottom, 10)
            Divider()
            List(form.visible) { row in
                PageLinkRow(row: row, form: form).listRowSeparator(.hidden)
            }
            .overlay {
                if form.visible.isEmpty { ContentUnavailableView.search(text: form.search) }
            }
            Divider()
            HStack(spacing: 12) {
                Text(form.summary).font(.callout).monospacedDigit().foregroundStyle(.secondary)
                Spacer()
                Text("Folder")
                TextField("Folder", text: $form.folder, prompt: Text("None"))
                    .labelsHidden()
                    .textFieldStyle(.roundedBorder)
                    .frame(width: 220)
                    .help("A new folder in the download folder, for everything from this page")
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 10)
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
