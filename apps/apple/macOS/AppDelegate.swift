import AppKit
import UserNotifications

final class AppDelegate: NSObject, NSApplicationDelegate {
    // Lazy, because the initialiser inherited from NSObject belongs to no actor.
    private(set) lazy var app = AppModel()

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

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    /// Opening the app again is a request to have the engine back.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        app.reconnectIfLost()
        return true
    }

    func applicationDidChangeOcclusionState(_ notification: Notification) {
        app.downloads.isOnScreen = NSApp.occlusionState.contains(.visible)
    }

    func applicationWillTerminate(_ notification: Notification) {
        app.engine.finish()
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
