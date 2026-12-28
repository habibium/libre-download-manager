import LdmKit
import SwiftUI

/// The address of a page whose links are to be listed.
struct PageAddressRow: View {
    @Bindable var form: PageForm
    @FocusState private var isEditing: Bool
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let isLarge = typeSize.isAccessibilitySize
        let layout = isLarge ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout())
        layout {
            TextField("Address of the page", text: $form.address, prompt: Text(verbatim: "https://"))
                .labelsHidden()
                .linkField()
                .focused($isEditing)
                .onSubmit(form.look)
                .accessibilityIdentifier("page")
            if form.progress == .looking {
                ProgressView().controlSize(.small).accessibilityLabel("Reading the page")
            } else {
                Button("Show Links", action: form.look).disabled(!form.canLook)
            }
        }
        .onAppear { isEditing = form.address.isEmpty }
        if case .failed(let message) = form.progress {
            Label(message, systemImage: "exclamationmark.triangle.fill").symbolRenderingMode(.multicolor)
        }
        if let error = form.error {
            Label(error, systemImage: "exclamationmark.triangle.fill")
                .symbolRenderingMode(.multicolor)
                .textSelection(.enabled)
        }
    }
}

struct PageFilterPicker: View {
    @Bindable var form: PageForm

    var body: some View {
        Picker("Show", selection: $form.filter) {
            ForEach(form.filters, id: \.filter) { filter, count in
                Text("\(form.title(of: filter)) (\(count))").tag(filter)
            }
        }
        .pickerStyle(.menu)
    }
}

/// One link of a page, with what the page calls it.
struct PageLinkRow: View {
    let row: PageForm.Row
    let form: PageForm

    private var symbol: String {
        switch row.link.kind {
        case .torrent: "point.3.connected.trianglepath.dotted"
        case .media: "film"
        case .page: "globe"
        case .file: row.link.category.map { FileCategory.symbol(of: $0) } ?? "doc"
        }
    }

    var body: some View {
        CheckRow(
            title: row.link.title, symbol: symbol, help: Links.withoutPassword(row.link.url),
            isOn: form.chosen.contains(row.id),
            toggle: { form.toggle(row.id) }
        ) {
            if row.link.label != row.link.title { Text(row.link.label) }
        }
    }
}
