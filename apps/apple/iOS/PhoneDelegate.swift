import AppIntents
import LdmKit
import UIKit
import UserNotifications

@MainActor
final class PhoneDelegate: NSObject, UIApplicationDelegate {
    let phone = PhoneModel()

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        let phone = phone
        AppDependencyManager.shared.add(dependency: phone)
        phone.start()
        return true
    }

    /// Also when the system has started the app for this alone.
    func application(
        _ application: UIApplication, handleEventsForBackgroundURLSession identifier: String,
        completionHandler: @escaping () -> Void
    ) {
        phone.systemHasFetched(done: completionHandler)
    }
}

extension PhoneDelegate: UNUserNotificationCenterDelegate {
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        guard let id = Notifications.download(of: response.notification) else { return }
        await phone.downloads.reveal(id)
    }
}
