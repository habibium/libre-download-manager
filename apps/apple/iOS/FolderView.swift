import LdmKit
import LdmPhone
import SwiftUI

/// Another folder of this app for some downloads.
struct FolderForm {
    let ids: Set<DownloadID>
    let folders: AppFolders
    var name = ""

    /// Those that are there already.
    let existing: [String]

    init(ids: Set<DownloadID>, folders: AppFolders) {
        self.ids = ids
        self.folders = folders
        let content = try? FileManager.default.contentsOfDirectory(
            at: folders.documents, includingPropertiesForKeys: [.isDirectoryKey], options: .skipsHiddenFiles)
        existing = (content ?? [])
            .filter { (try? $0.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true }
            .map(\.lastPathComponent)
            .sorted { $0.localizedStandardCompare($1) == .orderedAscending }
    }

    var directory: String { folders.directory(named: name) ?? folders.documents.path }
}

struct FolderView: View {
    @State var form: FolderForm
    let downloads: DownloadsModel

    var body: some View {
        QuestionForm(title: "Move to Folder", confirm: "Move") { () async throws(EngineError) in
            downloads.move(form.ids, to: form.directory)
        } fields: {
            Section {
                TextField("Folder", text: $form.name, prompt: Text(PhoneModel.appName)).autocorrectionDisabled()
            } footer: {
                Text(
                    "A new or existing folder in the Files app. Without a name, files go back to \(PhoneModel.appName)")
            }
            if !form.existing.isEmpty {
                Section("Existing folders") {
                    ForEach(form.existing, id: \.self) { name in
                        Button {
                            form.name = name
                        } label: {
                            HStack {
                                Label(name, systemImage: "folder").lineLimit(1).truncationMode(.middle)
                                Spacer()
                                if form.name == name { Image(systemName: "checkmark").foregroundStyle(.tint) }
                            }
                            .contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(form.name == name ? .isSelected : [])
                    }
                }
            }
        }
    }
}
