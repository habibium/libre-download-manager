import Accessibility
import LdmKit
import SwiftUI

/// A line that tells something and offers what helps.
struct Notice<Actions: View>: View {
    let text: String
    let symbol: String
    var dismiss: (@MainActor () -> Void)?
    @ViewBuilder let actions: Actions

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 10) {
                message.lineLimit(1)
                Spacer(minLength: 0)
                actions.controlSize(.regular)
                close
            }
            VStack(alignment: .leading, spacing: 8) {
                HStack(alignment: .firstTextBaseline) {
                    message.fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                    close
                }
                HStack { actions.controlSize(.regular) }
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
    }

    private var message: some View {
        Label(text, systemImage: symbol)
    }

    @ViewBuilder private var close: some View {
        if let dismiss {
            Button("Close", systemImage: "xmark", action: dismiss)
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .help("Close")
        }
    }
}

/// Everything that belongs above the list: what is wrong, how fast it goes, and what to show.
struct ListHeader: View {
    let host: any DownloadHost
    let connect: @MainActor () -> Void
    let showStatistics: @MainActor () -> Void

    private var downloads: DownloadsModel { host.downloads }

    var body: some View {
        if downloads.list.isEmpty {
            // What happens after the last download also has to be seen once the list is cleared.
            VStack(spacing: 0) { PlanBanners(downloads: downloads) }
        } else {
            VStack(spacing: 0) {
                if case .lost(_, let details, let action) = downloads.connection {
                    Notice(text: details, symbol: "exclamationmark.triangle") {
                        Button(action, action: connect)
                    }
                    Divider()
                }
                if let shortage = downloads.shortage {
                    Notice(text: shortage.description, symbol: "internaldrive") {
                        Button("Free Up Space", action: host.freeUpSpace)
                    }
                    Divider()
                }
                PlanBanners(downloads: downloads)
                if downloads.list.isBusy, downloads.connection == .connected {
                    Button(action: showStatistics) {
                        TotalSpeed(downloads: downloads)
                    }
                    .buttonStyle(.plain)
                    .help("Show statistics")
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                }
                FilterPicker(list: downloads.list, categories: downloads.settings?.categories ?? [])
                    .padding(.horizontal, 16)
                    .padding(.vertical, 8)
                if #unavailable(macOS 26, iOS 26) { Divider() }
            }
        }
    }
}

/// Beside each other, or one below the other rather than with broken names.
struct ButtonRow<Buttons: View>: View {
    @ViewBuilder let buttons: Buttons

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack { buttons }.lineLimit(1)
            VStack(alignment: .leading) { buttons }
        }
        // The one that forms use stretches, so everything would seem to fit.
        .labelStyle(.titleAndIcon)
    }
}

extension View {
    /// Offers for a while to bring back what was removed.
    func offersUndo(of downloads: DownloadsModel) -> some View {
        modifier(UndoOffer(downloads: downloads))
    }
}

private struct UndoOffer: ViewModifier {
    let downloads: DownloadsModel
    @Environment(\.undoManager) private var undoManager
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        content
            .overlay(alignment: .bottom) {
                if let removal = downloads.removal {
                    HStack(spacing: 14) {
                        Text(removal.title).lineLimit(1).truncationMode(.middle)
                        Button("Undo", action: downloads.undoRemoval)
                            .buttonStyle(.borderless)
                            .fontWeight(.semibold)
                    }
                    .padding(.horizontal, 18)
                    .padding(.vertical, 10)
                    .floating()
                    .padding()
                    .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
                }
            }
            .animation(.default, value: downloads.removal)
            // So that "Undo" in the menu and its shortcut do the same.
            .onChange(of: downloads.removal?.id) {
                undoManager?.removeAllActions(withTarget: downloads)
                guard let removal = downloads.removal else { return }
                AccessibilityNotification.Announcement("\(removal.title). You can undo this.").post()
                undoManager?.registerUndo(withTarget: downloads) { downloads in
                    MainActor.assumeIsolated { downloads.undoRemoval() }
                }
                undoManager?.setActionName("Remove")
            }
    }
}
