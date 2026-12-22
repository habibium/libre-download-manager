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

    @State private var links: [String]?
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            List {
                if let links, !links.isEmpty {
                    Section {
                        ForEach(links, id: \.self) { link in
                            Text(link).lineLimit(2).truncationMode(.middle)
                        }
                    } footer: {
                        Text("The download starts when you open Libre Download Manager.")
                    }
                }
                if let problem {
                    Label(problem, systemImage: "exclamationmark.triangle.fill")
                        .symbolRenderingMode(.multicolor)
                }
            }
            .overlay {
                if links?.isEmpty == true {
                    ContentUnavailableView("No Web Link Found", systemImage: "link")
                }
            }
            .navigationTitle("Add Download")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel", role: .cancel, action: finish)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Add", action: add).disabled(links?.isEmpty != false)
                }
            }
        }
        .task { links = await find() }
    }

    private func add() {
        do {
            guard let shared = SharedLinks() else {
                problem = "This copy of the app was signed without a shared folder, so it cannot take links from here."
                return
            }
            try shared.add(links ?? [])
            finish()
        } catch {
            problem = error.localizedDescription
        }
    }

    private func find() async -> [String] {
        var texts: [LinkText] = []
        for attachment in attachments {
            let text: LinkText? = await withCheckedContinuation { continuation in
                _ = attachment.loadTransferable(type: LinkText.self) { continuation.resume(returning: try? $0.get()) }
            }
            if let text { texts.append(text) }
        }
        return Links.find(in: texts.joined)
    }
}
