import LdmKit
import SwiftUI

struct GeneralSettings: View {
    let downloads: DownloadsModel

    var body: some View {
        if let settings = downloads.settings {
            SettingsForm(editor: SettingsEditor(engine: downloads.engine, settings: settings), downloads: downloads)
        } else {
            ContentUnavailableView(
                "The Download Engine Is Not Running", systemImage: "exclamationmark.triangle",
                description: Text("Its settings can be changed once it runs")
            )
            .frame(height: 240)
        }
    }
}

private struct SettingsForm: View {
    @State var editor: SettingsEditor
    let downloads: DownloadsModel
    @State private var isChoosingFolder = false

    var body: some View {
        Form {
            Section {
                LabeledContent("Download folder") {
                    FolderButton(path: editor.values.downloadDirectory, isChoosing: $isChoosingFolder)
                }
                EngineNumberRows(editor: editor)
            }
            Section {
                SpeedLimitRows(limit: $editor.limit, commit: editor.applyLimit)
            } footer: {
                Text("Applies to all downloads together")
            }
        }
        .formStyle(.grouped)
        .folderPicker(isPresented: $isChoosingFolder, current: editor.values.downloadDirectory) {
            editor.setDownloadDirectory($0)
        }
        .followsSettings(of: downloads, in: editor)
    }
}
