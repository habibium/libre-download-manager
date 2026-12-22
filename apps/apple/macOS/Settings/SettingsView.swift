import LdmKit
import SwiftUI

struct SettingsView: View {
    let app: AppModel

    var body: some View {
        TabView {
            GeneralSettings(downloads: app.downloads)
                .tabItem { Label("General", systemImage: "gearshape") }
            BrowserSettings(setup: app.browsers)
                .tabItem { Label("Browsers", systemImage: "globe") }
            TerminalSettings(setup: app.terminal)
                .tabItem { Label("Command Line", systemImage: "terminal") }
        }
        .frame(width: 500)
        .fixedSize(horizontal: false, vertical: true)
    }
}
