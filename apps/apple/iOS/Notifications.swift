import Foundation
import LdmKit
import UserNotifications

enum Notifications {
    /// Nothing happens without permission.
    static func show(_ download: Download) {
        let content = UNMutableNotificationContent()
        content.title = download.state == .completed ? "Download finished" : "Download failed"
        content.body = download.filename
        content.userInfo = ["id": NSNumber(value: download.id)]
        let request = UNNotificationRequest(identifier: "download-\(download.id)", content: content, trigger: nil)
        UNUserNotificationCenter.current().add(request)
    }

    static func download(of notification: UNNotification) -> DownloadID? {
        (notification.request.content.userInfo["id"] as? NSNumber)?.uint64Value
    }

    /// The system asks the user only once.
    static func askForPermission() async {
        _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert])
    }
}
