import LdmKit
import SwiftUI

struct VideoSettings: View {
    @Bindable var editor: SettingsEditor
    @State private var programs: VideoPrograms

    init(editor: SettingsEditor, engine: any Engine) {
        self.editor = editor
        _programs = State(initialValue: VideoPrograms(engine: engine))
    }

    var body: some View {
        Section {
            Picker("Quality", selection: $editor.media.quality) {
                ForEach(editor.media.qualities, id: \.self) { Text($0.title).tag($0) }
            }
            if editor.media.format.hasPicture {
                Toggle(isOn: $editor.media.playsEverywhere) {
                    Text("Plays everywhere (MP4)")
                    Text("Also on televisions and older devices, but often larger or less sharp")
                }
                CommittedField(value: editor.media.subtitles.joined(separator: ", "), prompt: "en, de") { text in
                    let languages = text.split { ",; ".contains($0) }.map(String.init)
                    editor.media.subtitles = languages
                    return languages.joined(separator: ", ")
                } label: {
                    Text("Subtitles")
                    Text("Languages by their short names, as far as a video has them")
                }
            }
        } footer: {
            Text("What the add dialog suggests, and what counts for videos that are added together")
        }
        ProgramSection(programs: programs)
        Section {
            Toggle(isOn: $editor.media.updatesTools) {
                Text("Keep the programs up to date")
                Text("Sites change often, and older programs stop working with them")
            }
        }
        .task { await programs.load() }
    }
}

/// yt-dlp and what it needs: which version, from where, and getting or removing them.
private struct ProgramSection: View {
    let programs: VideoPrograms

    var body: some View {
        Section {
            if let tools = programs.tools {
                ForEach(tools.tools) { tool in
                    LabeledContent {
                        Text(tool.state).monospacedDigit()
                    } label: {
                        Text(tool.name)
                        if !tool.description.isEmpty { Text(tool.description) }
                    }
                }
                if let progress = tools.progress {
                    ProgressView(value: progress) {
                        Text("Getting the programs, \(Format.percent(progress))").monospacedDigit()
                    }
                } else if tools.downloadSize > 0 || tools.canBeRemoved {
                    HStack {
                        if tools.downloadSize > 0 {
                            let size = Format.roundSize(tools.downloadSize)
                            Button(tools.isReady ? "Update (\(size))" : "Get Them (\(size))") {
                                Task { await programs.install() }
                            }
                        }
                        if tools.canBeRemoved {
                            Button("Remove") { Task { await programs.remove() } }
                        }
                    }
                }
            } else if programs.error == nil {
                ProgressView().controlSize(.small).accessibilityLabel("Looking for the programs")
            }
            if let error = programs.error {
                Label(error, systemImage: "exclamationmark.triangle.fill")
                    .symbolRenderingMode(.multicolor)
                    .textSelection(.enabled)
            }
        } header: {
            Text("Programs for videos")
        } footer: {
            Text("They are free, come from their projects on GitHub and are used only by this app")
        }
    }
}
