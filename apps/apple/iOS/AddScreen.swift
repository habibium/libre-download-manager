import LdmKit
import LdmPhone
import SwiftUI

struct AddScreen: View {
    @Bindable var form: AddForm
    let folders: AppFolders
    /// Receives the newest download, if there is one.
    let done: @MainActor (DownloadID?) -> Void

    private static let appName = Bundle.main.infoDictionary?["CFBundleDisplayName"] as? String ?? ""

    @State private var folder = ""
    @State private var showsOptions = false
    @FocusState private var isEditingLinks: Bool
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Links", text: $form.text, prompt: Text("https://"), axis: .vertical)
                        .lineLimit(2...8)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .focused($isEditingLinks)
                        .accessibilityIdentifier("links")
                    if let error = form.error {
                        Label(error, systemImage: "exclamationmark.triangle.fill")
                            .symbolRenderingMode(.multicolor)
                            .accessibilityIdentifier("error")
                    }
                    PasteButton(payloadType: LinkText.self) { items in
                        form.add(Links.find(in: items.joined))
                    }
                } footer: {
                    Text("Put each link on its own line")
                }

                Section {
                    if form.takesFilename {
                        LabeledContent("File name") {
                            TextField("File name", text: $form.filename, prompt: Text("Optional"))
                                .multilineTextAlignment(.trailing)
                                .autocorrectionDisabled()
                        }
                    }
                    LabeledContent("Folder") {
                        TextField("Folder", text: $folder, prompt: Text("Optional"))
                            .multilineTextAlignment(.trailing)
                            .autocorrectionDisabled()
                    }
                } footer: {
                    Text("You find it in the Files app under On My \(UIDevice.current.model), \(Self.appName)")
                }

                Section {
                    DisclosureGroup("More options", isExpanded: $showsOptions) {
                        NumberRow(value: $form.connections, range: EngineSettings.connectionRange) {
                            Text("Connections")
                        }
                        SpeedLimitRows(limit: $form.limit)
                        Toggle("Start paused", isOn: $form.startsPaused)
                    }
                }
            }
            .disabled(form.isBusy)
            .navigationTitle("Add Download")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel", role: .cancel) {
                        form.abandon()
                        dismiss()
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if form.isBusy {
                        ProgressView()
                    } else {
                        Button("Add", action: submit).disabled(!form.canSubmit)
                    }
                }
            }
            .onAppear { isEditingLinks = form.links.isEmpty }
            .interactiveDismissDisabled(form.isBusy)
        }
    }

    private func submit() {
        form.directory = folders.directory(named: folder)
        Task {
            let result = await form.submit()
            if result.isDone || result.newest != nil { done(result.newest) }
            if result.isDone { dismiss() }
        }
    }
}
