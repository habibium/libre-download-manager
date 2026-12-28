import LdmKit
import SwiftUI

struct GeneralSettings: View {
    @Bindable var editor: SettingsEditor
    @Bindable var app: AppModel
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
        Section {
            Toggle(isOn: $editor.startsAtLogin) {
                Text("Start at login")
                Text("Unfinished and planned downloads go on without opening the app")
            }
            Toggle(isOn: Bindable(app.clipboard).isOn) {
                Text("Offer links from the clipboard")
                Text("Looks at it only when you switch to this app")
            }
            Toggle(isOn: $app.showsMenuBarItem) {
                Text("Show the speed in the menu bar")
                Text("The app then stays open when you close its window")
            }
        }
        CategorySettings(editor: editor)
    }
}

struct DownloadSettings: View {
    @Bindable var editor: SettingsEditor

    var body: some View {
        Section { QueueRows(editor: editor) }
        Section {
            Toggle(isOn: $editor.keepsAwake) {
                Text("Keep the Mac awake")
                Text("It does not sleep while something is running. The display may")
            }
        }
        Section { UnpackRows(editor: editor) }
        CommandRows(editor: editor)
    }
}

/// What to start after each download.
private struct CommandRows: View {
    @Bindable var editor: SettingsEditor
    @State private var isChoosing = false
    @FocusState private var isEditing: Bool

    var body: some View {
        Section {
            Toggle(isOn: $editor.command.isOn) {
                Text("Run a program after each download")
                Text("Such as one that sorts or checks files")
            }
            .onChange(of: editor.command.isOn, editor.applyCommand)
            if editor.command.isOn {
                LabeledContent("Program") {
                    HStack {
                        Text(editor.command.program.isEmpty ? "None" : editor.command.program)
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .help(editor.command.program)
                        Button("Choose…") { isChoosing = true }
                            .fileImporter(
                                isPresented: $isChoosing, allowedContentTypes: [.application, .executable, .script]
                            ) { result in
                                guard case .success(let file) = result else { return }
                                editor.command.use(file)
                                editor.applyCommand()
                            }
                    }
                }
                TextField("Arguments", text: $editor.command.arguments, prompt: Text(verbatim: CommandFields.file))
                    .autocorrectionDisabled()
                    .focused($isEditing)
                    .onSubmit(editor.applyCommand)
                    .onChange(of: isEditing) { if !isEditing { editor.applyCommand() } }
            }
        } footer: {
            if editor.command.isOn {
                Text("\(CommandFields.file) stands for the finished file. Put quotes around arguments with spaces")
            }
        }
    }
}
