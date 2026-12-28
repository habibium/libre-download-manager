import LdmKit
import SwiftUI

/// For keyboards, and for the menu bar of the iPad.
struct PhoneCommands: Commands {
    let phone: PhoneModel

    var body: some Commands {
        CommandGroup(replacing: .newItem) {
            Button("Add Download") { phone.downloads.open() }.keyboardShortcut("n")
            Button("Links on a Page…", action: phone.openPageLinks).keyboardShortcut("l")
        }
        CommandMenu("Downloads") {
            PageItems(phone: phone)
            Divider()
            Button("Pause All", action: phone.downloads.pauseAll)
                .keyboardShortcut(".", modifiers: [.command, .option])
            Button("Resume All", action: phone.downloads.resumeAll)
                .keyboardShortcut("/", modifiers: [.command, .option])
            PlanItems(downloads: phone.downloads)
        }
    }
}

private struct PageItems: View {
    let phone: PhoneModel

    private var ids: Set<DownloadID> {
        if case .download(let id) = phone.page { [id] } else { [] }
    }

    var body: some View {
        DownloadMenu(host: phone, ids: ids, isInMenuBar: true)
    }
}
