import LdmKit
import SwiftUI

/// The speed limit of one or more downloads while it is being edited.
struct SpeedLimitForm: Identifiable {
    var id: Set<DownloadID> { ids }
    let ids: Set<DownloadID>
    let title: String
    var limit: SpeedLimitField

    @MainActor
    init?(_ items: [DownloadItem]) {
        guard let first = items.first else { return nil }
        ids = Set(items.map(\.id))
        title = items.count == 1 ? first.filename : "\(items.count) downloads"
        limit = SpeedLimitField(first.download.speedLimit)
        // Opening this dialog means to set one.
        self.limit.isOn = true
    }
}

struct SpeedLimitView: View {
    @State var form: SpeedLimitForm
    let apply: @MainActor (UInt64, Set<DownloadID>) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Form {
            Section {
                SpeedLimitRows(limit: $form.limit)
            } header: {
                Text(form.title).lineLimit(1).truncationMode(.middle)
            }
        }
        .formStyle(.grouped)
        .navigationTitle("Speed Limit")
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Cancel", role: .cancel) { dismiss() }
            }
            ToolbarItem(placement: .confirmationAction) {
                Button("Apply") {
                    if let limit = form.limit.value { apply(limit, form.ids) }
                    dismiss()
                }
                .disabled(form.limit.value == nil)
            }
        }
    }
}

/// The pair of rows that sets a speed limit, used wherever one can be set.
struct SpeedLimitRows: View {
    var title: LocalizedStringKey = "Limit speed"
    @Binding var limit: SpeedLimitField
    var commit: @MainActor () -> Void = {}

    var body: some View {
        Toggle(title, isOn: $limit.isOn)
            .onChange(of: limit.isOn, commit)
        LabeledContent("Maximum") {
            TextField("Maximum", text: $limit.text)
                .labelsHidden()
                .multilineTextAlignment(.trailing)
                .onSubmit {
                    limit.tidy()
                    commit()
                }
        }
        .disabled(!limit.isOn)
    }
}
