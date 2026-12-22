import LdmKit
import SwiftUI

struct AddView: View {
    @Bindable var form: AddForm
    /// Receives the newest download, if there is one.
    let done: (DownloadID?) -> Void

    @State private var isChoosingFolder = false
    @State private var showsOptions = false
    @FocusState private var isEditingLinks: Bool
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Form {
            Section {
                TextEditor(text: $form.text)
                    .font(.body)
                    .scrollContentBackground(.hidden)
                    .frame(minHeight: 60, maxHeight: 160)
                    .focused($isEditingLinks)
                    .onKeyPress(keys: [.return], phases: .down, action: pressedReturn)
                    .accessibilityLabel("Links")
                    .accessibilityIdentifier("links")
                if let error = form.error {
                    Label(error, systemImage: "exclamationmark.triangle.fill")
                        .symbolRenderingMode(.multicolor)
                        .textSelection(.enabled)
                        .accessibilityIdentifier("error")
                }
            } header: {
                HStack {
                    Text("Links")
                    Spacer()
                    PasteButton(payloadType: LinkText.self) { items in
                        form.add(Links.find(in: items.joined))
                    }
                    .controlSize(.small)
                }
            } footer: {
                Text("Put each link on its own line")
            }

            Section {
                if form.takesFilename {
                    TextField("File name", text: $form.filename, prompt: Text("Optional"))
                        .onSubmit(submit)
                }
                LabeledContent("Folder") {
                    FolderButton(path: form.shownDirectory, isChoosing: $isChoosingFolder)
                }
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
        .formStyle(.grouped)
        .disabled(form.isBusy)
        .frame(width: 480)
        .fixedSize(horizontal: false, vertical: true)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Cancel", role: .cancel) {
                    form.abandon()
                    dismiss()
                }
            }
            ToolbarItem(placement: .confirmationAction) {
                Button(form.isBusy ? "Adding…" : "Add", action: submit)
                    .disabled(!form.canSubmit)
            }
        }
        .folderPicker(isPresented: $isChoosingFolder, current: form.shownDirectory) { form.directory = $0 }
        .defaultFocus($isEditingLinks, true)
    }

    /// Return adds a single link, but starts a new line once there are several.
    private func pressedReturn(_ press: KeyPress) -> KeyPress.Result {
        let adds = press.modifiers.contains(.command) || (!press.modifiers.contains(.shift) && form.links.count == 1)
        guard adds else { return .ignored }
        submit()
        return .handled
    }

    private func submit() {
        Task {
            let result = await form.submit()
            if result.isDone || result.newest != nil { done(result.newest) }
            if result.isDone { dismiss() }
        }
    }
}

/// Shows a folder and lets the user pick another one.
struct FolderButton: View {
    let path: String
    @Binding var isChoosing: Bool

    var body: some View {
        HStack {
            Label {
                Text(FileManager.default.displayName(atPath: path))
                    .lineLimit(1)
                    .truncationMode(.middle)
            } icon: {
                Image(systemName: "folder")
            }
            .help(path)
            Button("Choose…") { isChoosing = true }
        }
    }
}

extension View {
    func folderPicker(isPresented: Binding<Bool>, current: String, picked: @escaping (String) -> Void) -> some View {
        fileImporter(isPresented: isPresented, allowedContentTypes: [.folder]) { result in
            if case .success(let folder) = result { picked(folder.path) }
        }
        .fileDialogDefaultDirectory(URL(filePath: current, directoryHint: .isDirectory))
    }
}
