import Foundation

public enum AppLocation {
    /// Whether programs elsewhere may refer to `bundle`. Not so on a disk image, or where the
    /// system runs a fresh download from a random folder until the user has moved it.
    public static func isPermanent(_ bundle: URL) -> Bool {
        if bundle.path.contains("/AppTranslocation/") { return false }
        #if canImport(Darwin)
            let values = try? bundle.resourceValues(forKeys: [.volumeIsReadOnlyKey])
            return values?.volumeIsReadOnly != true
        #else
            return true
        #endif
    }
}

/// A download has ended while the app may be closed. The engine starts the app with this in its
/// environment, to be shown as a notification.
public struct Announcement: Decodable, Sendable, Equatable {
    public var id: UInt64
    public var title: String
    public var body: String

    public init?(environment: [String: String] = ProcessInfo.processInfo.environment) {
        guard let text = environment["LDM_NOTIFICATION"],
            let announcement = try? JSONDecoder().decode(Self.self, from: Data(text.utf8))
        else { return nil }
        self = announcement
    }
}
