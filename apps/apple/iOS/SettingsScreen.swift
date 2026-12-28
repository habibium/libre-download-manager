import LdmKit
import SwiftUI

/// The groups of the settings, each with a page of its own.
struct SettingsScreen: View {
    let phone: PhoneModel
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                if let settings = phone.downloads.settings {
                    Groups(
                        editor: SettingsEditor(engine: phone.engine, settings: settings), phone: phone)
                } else {
                    // The engine could not be opened; the list says why.
                    Form { AboutSections() }.plainHeaders()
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

private struct Groups: View {
    @State var editor: SettingsEditor
    let phone: PhoneModel

    var body: some View {
        Form {
            Section {
                page("General", "gearshape") {
                    Section {
                        Toggle(isOn: Bindable(phone.clipboard).isOn) {
                            Text("Offer links from the clipboard")
                            Text("The app only asks whether there is one. It reads the link when you tap “Paste”")
                        }
                    }
                    CategorySettings(editor: editor)
                }
                page("Downloads", "arrow.down.circle") {
                    Section { QueueRows(editor: editor) }
                    Section { UnpackRows(editor: editor) }
                }
                page("Speed and Times", "gauge.with.dots.needle.67percent") { SpeedSettings(editor: editor) }
                page("Network", "network") {
                    ProxySettingsRows(editor: editor)
                    LoginSettings(engine: phone.engine)
                    MirrorSettings(editor: editor)
                }
                page("Torrents", "point.3.connected.trianglepath.dotted") {
                    Section {
                        Text(
                            "Torrents run while this app is open. The system does not let them go on in the background")
                    }
                    TorrentSettings(editor: editor)
                }
            }
            AboutSections()
        }
        .plainHeaders()
        .followsSettings(of: phone.downloads, in: editor)
    }

    private func page(
        _ title: LocalizedStringKey, _ symbol: String, @ViewBuilder rows: @escaping () -> some View
    ) -> some View {
        NavigationLink {
            Form { rows() }
                .plainHeaders()
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                // What was typed last, when the way back is taken without closing the keyboard.
                .onDisappear(perform: editor.applyFields)
        } label: {
            Label(title, systemImage: symbol)
        }
    }
}

private struct AboutSections: View {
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
