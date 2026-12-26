import LdmKit
import SwiftUI

/// Opens the screen that the environment names, for `simctl io screenshot`.
@main
struct PicturesApp: App {
    @State private var phone = PhoneModel(engine: StillEngine())
    private let name = ProcessInfo.processInfo.environment["LDM_PICTURE"] ?? "list"

    var body: some Scene {
        WindowGroup {
            screen
                .task {
                    phone.connect()
                    while phone.downloads.settings == nil { try? await Task.sleep(for: .milliseconds(20)) }
                    prepare()
                }
        }
    }

    @ViewBuilder private var screen: some View {
        if name.hasPrefix("settings-"), let settings = phone.downloads.settings {
            NavigationStack {
                Form { group(SettingsEditor(engine: phone.engine, settings: settings)) }
                    .plainHeaders()
                    .navigationTitle(name.dropFirst("settings-".count).capitalized)
                    .navigationBarTitleDisplayMode(.inline)
            }
        } else if name == "settings" {
            SettingsScreen(phone: phone).id(phone.downloads.settings == nil)
        } else {
            DownloadsScreen(phone: phone)
        }
    }

    @ViewBuilder private func group(_ editor: SettingsEditor) -> some View {
        switch name {
        case "settings-speed": SpeedSettings(editor: editor)
        case "settings-network":
            ProxySettingsRows(editor: editor)
            LoginSettings(engine: phone.engine)
        default: CategorySettings(editor: editor)
        }
    }

    private func item(_ matches: (Download) -> Bool) -> DownloadItem? {
        phone.downloads.list.items.first { matches($0.base) }
    }

    private func prepare() {
        let downloads = phone.downloads
        switch name {
        case "plans":
            Task {
                _ = try? await phone.engine.updateSettings(
                    SettingsChange {
                        $0.slowNow = true
                        $0.downloadHours = TimeWindow(isOn: true)
                    })
            }
            phone.clipboard.isOn = true
            phone.clipboard.considerHidden()
        case "add-many":
            downloads.open(Offer(links: ["https://files.example.org/[001-120].jpg", "https://youtu.be/one"]))
        case "settings-speed":
            Task {
                _ = try? await phone.engine.updateSettings(
                    SettingsChange { $0.slowHours = TimeWindow(isOn: true, days: 0b001_1111, from: 1320, to: 420) })
            }
        case "add": downloads.open()
        case "page":
            phone.openPageLinks()
            phone.linkPage?.address = "https://example.org/course"
            phone.linkPage?.look()
        case "details": if let item = item({ $0.state == .downloading }) { phone.show(.download(item.id)) }
        case "expired": if let item = item(\.needsNewLink) { phone.show(.download(item.id)) }
        case "webpage": if let item = item(\.isPage) { phone.show(.download(item.id)) }
        case "rename": if let item = item({ $0.state == .downloading }) { phone.rename(item.id) }
        case "link": if let item = item(\.needsNewLink) { phone.enterLink(for: item.id) }
        case "start": if let item = item({ $0.startAt != nil }) { phone.planStart(of: [item.id]) }
        case "folder":
            if let item = item({ $0.state == .completed }) { phone.chooseFolder(for: [item.id], retries: false) }
        default: break
        }
    }
}
