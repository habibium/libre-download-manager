import LdmKit
import SwiftUI

struct SettingsScreen: View {
    let phone: PhoneModel
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                if let settings = phone.downloads.settings {
                    SettingsForm(
                        editor: SettingsEditor(engine: phone.engine, settings: settings), downloads: phone.downloads)
                } else {
                    // The engine could not be opened; the list says why.
                    Form { GeneralSections() }.plainHeaders()
                }
            }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}

private struct SettingsForm: View {
    @State var editor: SettingsEditor
    let downloads: DownloadsModel

    var body: some View {
        Form {
            Section { QueueRows(editor: editor) }
            SpeedSettings(editor: editor)
            MirrorSettings(editor: editor)
            Section {
                Text("Torrents run while this app is open. The system does not let them go on in the background")
            } header: {
                Text("Torrents")
            }
            TorrentSettings(editor: editor)
            GeneralSections()
        }
        .plainHeaders()
        .followsSettings(of: downloads, in: editor)
    }
}

private struct GeneralSections: View {
    private static let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
    private static let website = URL(string: "https://github.com/habibium/libre-download-manager")!

    var body: some View {
        Section("Background") {
            Text(
                """
                When you leave the app, the system goes on with your downloads. It decides itself how fast, and speed \
                limits do not apply. Torrents, downloads that a server cannot continue, and links with a password only \
                run while the app is open. If you swipe the app away, everything waits until you open it again.
                """)
        }
        Section {
            LabeledContent("Version", value: Self.version)
            Link("Source Code and Help", destination: Self.website)
        } footer: {
            Text("Free software under the GNU General Public License, version 3 or later")
        }
    }
}
