import LdmKit
import SwiftUI

enum SettingsTab: Hashable {
    case general
    case speed
    case mirrors
    case torrents
    case browsers
    case terminal
}

struct SettingsView: View {
    @Bindable var app: AppModel

    var body: some View {
        TabView(selection: $app.settingsTab) {
            tab(.general, "General", "gearshape") { GeneralSections(editor: $0) }
            tab(.speed, "Speed", "gauge.with.dots.needle.67percent") { SpeedSettings(editor: $0) }
            tab(.mirrors, "Mirrors", "server.rack") { MirrorSettings(editor: $0) }
            tab(.torrents, "Torrents", "point.3.connected.trianglepath.dotted") { editor in
                TorrentSettings(editor: editor)
                DefaultAppSection()
            }
            BrowserSettings(setup: app.browsers)
                .tabItem { Label("Browsers", systemImage: "globe") }
                .tag(SettingsTab.browsers)
            TerminalSettings(setup: app.terminal)
                .tabItem { Label("Command Line", systemImage: "terminal") }
                .tag(SettingsTab.terminal)
        }
        .frame(width: 540)
        .fixedSize(horizontal: false, vertical: true)
        .followsAppearanceOfTests()
    }

    private func tab(
        _ tab: SettingsTab, _ title: LocalizedStringKey, _ symbol: String,
        @ViewBuilder rows: @escaping (SettingsEditor) -> some View
    ) -> some View {
        EngineSettingsForm(downloads: app.downloads, rows: rows)
            .tabItem { Label(title, systemImage: symbol) }
            .tag(tab)
    }
}
