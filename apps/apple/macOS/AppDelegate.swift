import AppKit
import UserNotifications

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let app = AppModel()

    func applicationWillFinishLaunching(_ notification: Notification) {
        // Before the launch has finished, or a click on a notification that started the app is lost.
        UNUserNotificationCenter.current().delegate = self
        // They would turn "--" in a link into a dash.
        for key in [
            "NSAutomaticDashSubstitutionEnabled", "NSAutomaticQuoteSubstitutionEnabled",
            "NSAutomaticPeriodSubstitutionEnabled", "NSAutomaticTextReplacementEnabled",
            "NSAutomaticSpellingCorrectionEnabled",
        ] {
            UserDefaults.standard.set(false, forKey: key)
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        app.start()
    }

    /// With its item in the menu bar, the app is still there to be used.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        !app.showsMenuBarItem
    }

    /// Opening the app again is a request to have the engine back.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        app.reconnectIfLost()
        return true
    }

    func applicationDidChangeOcclusionState(_ notification: Notification) {
        app.downloads.isOnScreen = app.showsMenuBarItem || NSApp.occlusionState.contains(.visible)
    }

    func applicationWillTerminate(_ notification: Notification) {
        app.finish()
    }
}

extension AppDelegate: UNUserNotificationCenterDelegate {
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        guard let id = Notifications.download(of: response.notification) else { return }
        await app.downloads.reveal(id)
    }
}
