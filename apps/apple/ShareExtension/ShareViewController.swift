import LdmKit
import SwiftUI
import UIKit

/// Collects the links from the share sheet for the app, which an extension cannot start.
final class ShareViewController: UIViewController {
    override func viewDidLoad() {
        super.viewDidLoad()
        let view = ShareView(
            attachments: (extensionContext?.inputItems as? [NSExtensionItem] ?? []).flatMap { $0.attachments ?? [] },
            finish: { [weak self] in self?.extensionContext?.completeRequest(returningItems: nil) })
        let host = UIHostingController(rootView: view)
        addChild(host)
        host.view.frame = self.view.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        self.view.addSubview(host.view)
        host.didMove(toParent: self)
    }
}

private struct ShareView: View {
    let attachments: [NSItemProvider]
    let finish: @MainActor () -> Void

    @State private var offer: Offer?
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            List {
                if let offer, !offer.isEmpty {
                    Section {
                        ForEach(offer.links, id: \.self) { link in
                            Label {
                                Text(Links.torrentName(link) ?? link).lineLimit(2).truncationMode(.middle)
                            } icon: {
                                Image(systemName: "link")
                            }
                        }
                        ForEach(offer.torrents, id: \.name) { torrent in
                            Label(torrent.name, systemImage: "doc.on.doc").lineLimit(2).truncationMode(.middle)
                        }
                    } footer: {
                        Text(
                            offer.torrents.isEmpty
                                ? "The download starts when you open Libre Download Manager"
                                : "Open Libre Download Manager to choose the files and to start the download")
                    }
                }
                if let problem {
                    Label(problem, systemImage: "exclamationmark.triangle.fill")
                        .symbolRenderingMode(.multicolor)
                }
            }
            .overlay {
                if offer?.isEmpty == true, problem == nil {
                    ContentUnavailableView("No Link or Torrent File Found", systemImage: "link")
                }
            }
            .navigationTitle("Add Download")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel", role: .cancel, action: finish)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Add", action: add).disabled(offer?.isEmpty != false)
                }
            }
        }
        .task { await find() }
    }

    private func add() {
        do {
            guard let shared = SharedOffers() else {
                problem = "This copy of the app was signed without a shared folder, so it cannot take links from here."
                return
            }
            try shared.add(offer ?? Offer())
            finish()
        } catch {
            problem = error.localizedDescription
        }
    }

    private func find() async {
        var items: [OfferedItem] = []
        for attachment in attachments {
            let item: OfferedItem? = await withCheckedContinuation { continuation in
                _ = attachment.loadTransferable(type: OfferedItem.self) { result in
                    continuation.resume(returning: try? result.get())
                }
            }
            if let item { items.append(item) }
        }
        do throws(EngineError) {
            offer = try Offer(items)
        } catch {
            offer = Offer()
            problem = error.message
        }
    }
}
