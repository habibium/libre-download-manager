import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Offers to open torrents with this app, which it never takes from another one by itself.
struct DefaultAppSection: View {
    private static let magnet = "magnet"

    @State private var isDefault = false
    @State private var problem: String?

    var body: some View {
        Section {
            LabeledContent {
                if isDefault {
                    Text("Yes")
                } else {
                    Button("Use for Torrents", action: becomeDefault)
                }
            } label: {
                Text("Open torrents with this app")
                Text("Applies to magnet links in the browser and to torrent files in the Finder")
            }
        } footer: {
            if let problem { Text(problem) }
        }
        .onAppear(perform: check)
    }

    private func check() {
        let workspace = NSWorkspace.shared
        let apps = [
            URL(string: "\(Self.magnet):").flatMap { workspace.urlForApplication(toOpen: $0) },
            workspace.urlForApplication(toOpen: UTType.torrent),
        ]
        isDefault = apps.allSatisfy { $0?.standardizedFileURL == Bundle.main.bundleURL.standardizedFileURL }
    }

    private func becomeDefault() {
        Task {
            do {
                let app = Bundle.main.bundleURL
                try await NSWorkspace.shared.setDefaultApplication(at: app, toOpenURLsWithScheme: Self.magnet)
                try await NSWorkspace.shared.setDefaultApplication(at: app, toOpen: .torrent)
                problem = nil
            } catch {
                problem = error.localizedDescription
            }
            check()
        }
    }
}
