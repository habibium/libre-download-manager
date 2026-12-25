import LdmDaemon
import SwiftUI

@main
enum Main {
    @MainActor static func main() {
        if let announcement = Announcement() {
            // Started by the engine for this alone.
            Notifications.show(announcement)
        } else {
            LibreDownloadManagerApp.main()
        }
    }
}

struct LibreDownloadManagerApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate

    var body: some Scene {
        // The app quits with its only window; the engine goes on.
        Window("Downloads", id: "main") {
            MainView(app: delegate.app)
        }
        .defaultSize(width: 1040, height: 720)
        .commands { AppCommands(app: delegate.app) }

        Settings {
            SettingsView(app: delegate.app)
        }

        MenuBarExtra(isInserted: Bindable(delegate.app).showsMenuBarItem) {
            MenuBarItems(app: delegate.app)
        } label: {
            MenuBarLabel(app: delegate.app)
        }
    }
}
