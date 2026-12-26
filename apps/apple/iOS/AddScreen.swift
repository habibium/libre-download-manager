import LdmKit
import LdmPhone
import SwiftUI

struct AddScreen: View {
    @Bindable var form: AddForm
    let folders: AppFolders
    /// Receives what was added, the newest last.
    let done: @MainActor ([DownloadID]) -> Void
    /// Shows one that was in the list already.
    let reveal: @MainActor (DownloadID) -> Void

    @State private var folder = ""
    @State private var showsOptions = false
    @State private var isChoosingTorrents = false
    @FocusState private var isEditingLinks: Bool
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Links", text: $form.text, prompt: Text(verbatim: "https:// or magnet:"), axis: .vertical)
                        .lineLimit(2...8)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .focused($isEditingLinks)
                        .accessibilityIdentifier("links")
                    LinkRows(form: form)
                    FormErrorRow(form: form)
                    ViewThatFits(in: .horizontal) {
                        HStack { sources }
                        VStack(alignment: .leading) { sources }
                    }
                } footer: {
                    if form.text.isEmpty {
                        Text("One link per line. [001-120] in a link stands for all numbers from 1 to 120")
                    }
                }

                TorrentSections(form: form)

                Section {
                    PriorityRow(form: form)
                    LabeledContent {
                        TextField("Folder", text: $folder, prompt: Text("Optional"))
                            .multilineTextAlignment(.trailing)
                            .autocorrectionDisabled()
                    } label: {
                        Text("Folder")
                        if folder.isEmpty, let hint = form.folderHint { Text(hint) }
                    }
                } footer: {
                    Text("You find it in the Files app under On My \(UIDevice.current.model), \(PhoneModel.appName)")
                }

                Section {
                    DisclosureGroup("More options", isExpanded: $showsOptions) { MoreOptions(form: form) }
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
                        if let progress = form.adder.progress { Text(progress).monospacedDigit() } else { ProgressView() }
                    } else {
                        Button("Add", action: submit).disabled(!form.canSubmit)
                    }
                }
            }
            .onAppear { isEditingLinks = form.links.isEmpty && form.torrents.isEmpty }
            .onChange(of: form.hasWrongOption) { if form.hasWrongOption { showsOptions = true } }
            .interactiveDismissDisabled(form.isBusy)
            .modifier(KnownLinksAlert(adder: form.adder))
        }
    }

    @ViewBuilder private var sources: some View {
        PasteButton(payloadType: OfferedItem.self, onPaste: paste)
        Button("Torrent File…", systemImage: "folder") { isChoosingTorrents = true }
            .buttonStyle(.bordered)
            .fileImporter(
                isPresented: $isChoosingTorrents, allowedContentTypes: [.torrent], allowsMultipleSelection: true
            ) { result in
                if case .success(let files) = result { form.add(files: files) }
            }
    }

    private func paste(_ items: [OfferedItem]) {
        do throws(EngineError) {
            form.add(try Offer(items))
        } catch {
            form.complain(error.message)
        }
    }

    private func submit() {
        form.directory = folders.directory(named: folder)
        Task {
            let result = await form.submit()
            if result.isDone || !result.added.isEmpty { done(result.added) }
            if result.added.isEmpty, let known = form.adder.skipped { reveal(known) }
            if result.isDone { dismiss() }
        }
    }
}
