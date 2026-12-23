import SwiftUI

@main
struct PhoneApp: App {
    @UIApplicationDelegateAdaptor private var delegate: PhoneDelegate
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            DownloadsScreen(phone: delegate.phone).followsAppearanceOfTests()
        }
        .commands { PhoneCommands(phone: delegate.phone) }
        .onChange(of: phase, initial: true) { _, phase in
            switch phase {
            case .active: delegate.phone.becameActive()
            // Not only in the background: the system delays what is started there until the phone is
            // charging.
            case .inactive, .background: delegate.phone.leaves()
            @unknown default: break
            }
        }
    }
}
