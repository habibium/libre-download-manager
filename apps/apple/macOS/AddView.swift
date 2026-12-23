import LdmKit
import SwiftUI

struct AddView: View {
    @Bindable var form: AddForm
    /// Receives what was added, the newest last.
    let done: ([DownloadID]) -> Void

    @State private var isChoosingFolder = false
    @State private var isChoosingTorrents = false
    @State private var showsOptions = false
    @FocusState private var isEditingLinks: Bool
    @Environment(\.dismiss) private var dismiss

    /// Scrolls instead of growing out of the screen.
    private var height: CGFloat? { showsOptions || !form.torrents.isEmpty ? 600 : nil }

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
                FormErrorRow(form: form)
            } header: {
                HStack {
                    Text("Links")
                    Spacer()
                    PasteButton(payloadType: OfferedItem.self, onPaste: paste)
                    Button("Torrent File…") { isChoosingTorrents = true }
                        .fileImporter(
                            isPresented: $isChoosingTorrents, allowedContentTypes: [.torrent],
                            allowsMultipleSelection: true
                        ) { result in
                            if case .success(let files) = result { form.add(files: files) }
                        }
                }
                .controlSize(.small)
            } footer: {
                Text("Web and magnet links, each on its own line")
            }

            TorrentSections(form: form)

            Section {
                LabeledContent("Folder") {
                    FolderButton(path: form.shownDirectory, isChoosing: $isChoosingFolder)
                }
                PriorityRow(form: form)
            }

            Section {
                DisclosureGroup("More options", isExpanded: $showsOptions) { MoreOptions(form: form) }
            }
        }
        .formStyle(.grouped)
        .disabled(form.isBusy)
        .frame(width: 520, height: height)
        .fixedSize(horizontal: false, vertical: height == nil)
        .dropDestination(for: OfferedItem.self) { items, _ in
            paste(items)
            return true
        }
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
        .onChange(of: form.hasWrongOption) { if form.hasWrongOption { showsOptions = true } }
        .followsAppearanceOfTests()
    }

    /// Return adds a single link, but starts a new line once there are several.
    private func pressedReturn(_ press: KeyPress) -> KeyPress.Result {
        let adds = press.modifiers.contains(.command) || (!press.modifiers.contains(.shift) && form.links.count == 1)
        guard adds else { return .ignored }
        submit()
        return .handled
    }

    private func paste(_ items: [OfferedItem]) {
        do throws(EngineError) {
            form.add(try Offer(items))
        } catch {
            form.complain(error.message)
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
