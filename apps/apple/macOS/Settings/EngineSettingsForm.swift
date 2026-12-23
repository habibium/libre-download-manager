import LdmKit
import SwiftUI

/// Settings that the engine keeps, as far as it runs.
struct EngineSettingsForm<Rows: View>: View {
    let downloads: DownloadsModel
    @ViewBuilder let rows: (SettingsEditor) -> Rows

    var body: some View {
        if let settings = downloads.settings {
            EditedForm(
                editor: SettingsEditor(engine: downloads.engine, settings: settings), downloads: downloads, rows: rows)
        } else {
            ContentUnavailableView(
                "The Download Engine Is Not Running", systemImage: "exclamationmark.triangle",
                description: Text("Its settings can be changed once it runs")
            )
            .frame(height: 240)
        }
    }
}

private struct EditedForm<Rows: View>: View {
    @State var editor: SettingsEditor
    let downloads: DownloadsModel
    let rows: (SettingsEditor) -> Rows

    var body: some View {
        Form { rows(editor) }
            .formStyle(.grouped)
            .followsSettings(of: downloads, in: editor)
    }
}

struct GeneralSections: View {
    let editor: SettingsEditor
    @State private var isChoosingFolder = false

    var body: some View {
        Section {
            LabeledContent("Download folder") {
                FolderButton(path: editor.downloadDirectory, isChoosing: $isChoosingFolder)
            }
            .folderPicker(isPresented: $isChoosingFolder, current: editor.downloadDirectory) {
                editor.downloadDirectory = $0
            }
        }
        Section { QueueRows(editor: editor) }
    }
}
