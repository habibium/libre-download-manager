import Foundation
import LdmDaemon
import Observation

/// Keeps the browsers informed about where this app is, unless the user does not want that.
@MainActor
@Observable
final class BrowserSetup {
    private static let preference = "BrowserIntegration"

    private(set) var isOn = UserDefaults.standard.object(forKey: preference) as? Bool ?? true
    private(set) var browsers: [Browser] = []
    private(set) var problem: String?
    /// A place that will still be there tomorrow, unlike a disk image.
    let canRegister = AppLocation.isPermanent(Bundle.main.bundleURL)

    @ObservationIgnored private let integration = BrowserIntegration(
        host: Bundle.main.bundleURL.appending(path: "Contents/MacOS/ldm-native-host"))

    static var extensionFolder: URL? {
        Bundle.main.resourceURL?.appending(path: "extension", directoryHint: .isDirectory)
    }

    func setOn(_ isOn: Bool) {
        self.isOn = isOn
        UserDefaults.standard.set(isOn, forKey: Self.preference)
        update()
    }

    /// Finds new browsers and corrects entries from before the app was moved.
    func update() {
        problem = nil
        do {
            if !isOn {
                try integration.unregister()
            } else if canRegister {
                try integration.register()
            }
        } catch {
            problem = error.localizedDescription
        }
        browsers = integration.installed
    }

    func isRegistered(with browser: Browser) -> Bool {
        integration.isRegistered(with: browser)
    }
}

/// The `ldm` command.
@MainActor
@Observable
final class TerminalSetup {
    private(set) var status = CommandLineTool.Status.missing
    private(set) var problem: String?
    let canInstall = AppLocation.isPermanent(Bundle.main.bundleURL)

    @ObservationIgnored private let tool = CommandLineTool(
        tool: Bundle.main.bundleURL.appending(path: "Contents/MacOS/ldm"))

    func repair() {
        if canInstall { attempt { try tool.repair() } } else { status = tool.status }
    }

    func install() {
        attempt { try tool.install() }
    }

    func remove() {
        attempt { try tool.remove() }
    }

    private func attempt(_ change: () throws -> Void) {
        problem = nil
        do {
            try change()
        } catch {
            problem = error.localizedDescription
        }
        status = tool.status
    }
}
