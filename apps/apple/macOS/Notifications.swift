import Foundation
import LdmDaemon
import LdmKit
import UserNotifications

enum Notifications {
    private static let patience: TimeInterval = 10

    /// Returns once the system has taken the notification. Nothing happens without permission.
    static func show(_ announcement: Announcement) {
        let content = UNMutableNotificationContent()
        content.title = announcement.title
        content.body = announcement.body
        content.userInfo = ["id": NSNumber(value: announcement.id)]
        let request = UNNotificationRequest(identifier: "download-\(announcement.id)", content: content, trigger: nil)
        let taken = DispatchSemaphore(value: 0)
        UNUserNotificationCenter.current().add(request) { _ in taken.signal() }
        _ = taken.wait(timeout: .now() + patience)
    }

    static func download(of notification: UNNotification) -> DownloadID? {
        (notification.request.content.userInfo["id"] as? NSNumber)?.uint64Value
    }

    /// The system asks the user only once.
    static func askForPermission() async {
        _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert])
    }
}
