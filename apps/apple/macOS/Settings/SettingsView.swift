import LdmKit
import SwiftUI

enum SettingsTab: Hashable {
    case general
    case downloads
    case speed
    case videos
    case network
    case torrents
    case browsers
    case terminal
}

struct SettingsView: View {
    @Bindable var app: AppModel

    var body: some View {
        TabView(selection: $app.settingsTab) {
            tab(.general, "General", "gearshape") { GeneralSettings(editor: $0, app: app) }
            tab(.downloads, "Downloads", "arrow.down.circle") { DownloadSettings(editor: $0) }
            tab(.speed, "Speed and Times", "gauge.with.dots.needle.67percent") { SpeedSettings(editor: $0) }
            tab(.videos, "Videos", "film") { VideoSettings(editor: $0, engine: app.engine) }
            tab(.network, "Network", "network") { editor in
                ProxySettingsRows(editor: editor)
                LoginSettings(engine: app.engine)
                MirrorSettings(editor: editor)
            }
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
        .frame(width: 700, height: 620)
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
