import Accessibility
import LdmKit
import SwiftUI

/// Why nothing runs, why it is slow, and what happens at the end.
struct PlanBanners: View {
    let downloads: DownloadsModel

    var body: some View {
        ForEach(downloads.banners) { banner in
            if case .countdown = banner {
                TimelineView(.periodic(from: .now, by: 1)) { time in
                    notice(banner, banner.text(at: time.date))
                }
                .onAppear { AccessibilityNotification.Announcement(banner.text()).post() }
            } else {
                notice(banner, banner.text())
            }
            Divider()
        }
    }

    private func notice(_ banner: PlanBanner, _ text: String) -> some View {
        Notice(text: text, symbol: banner.symbol) {
            switch banner {
            case .countdown: Button("Cancel") { downloads.whenDone = .nothing }.buttonStyle(.borderedProminent)
            case .afterwards: Button("Cancel") { downloads.whenDone = .nothing }
            case .waiting: Button("Start Now", action: downloads.startWaiting)
            case .slow(_, let canTurnOff): if canTurnOff { Button("Turn Off") { downloads.isSlowNow = false } }
            }
        }
        .monospacedDigit()
    }
}

/// Offers what is in the clipboard.
struct ClipboardNotice: View {
    let offers: ClipboardOffers
    let downloads: DownloadsModel

    var body: some View {
        if let finding = offers.finding {
            Notice(text: finding.text, symbol: "doc.on.clipboard", dismiss: offers.dismiss) {
                switch finding {
                case .links(let links, _):
                    Button("Download…") {
                        offers.dismiss()
                        downloads.open(Offer(links: links))
                    }
                case .hidden:
                    // The system lets only this button read the clipboard without a question.
                    PasteButton(payloadType: OfferedItem.self) { items in
                        offers.dismiss()
                        downloads.open(items, otherwise: "There is no link in the clipboard")
                    }
                }
            }
        }
    }
}

/// Slow mode, and on a computer what happens when everything is done.
struct PlanItems: View {
    @Bindable var downloads: DownloadsModel

    var body: some View {
        Toggle("Slow Mode", systemImage: "tortoise", isOn: $downloads.isSlowNow)
        #if os(macOS)
            Menu("When Everything Is Done", systemImage: "power") {
                ForEach(WhenDone.allCases, id: \.self) { action in
                    Toggle(action.title, isOn: $downloads[whenDone: action])
                }
            }
        #endif
    }
}
