import AppKit
import LdmDaemon
import SwiftUI

struct BrowserSettings: View {
    let setup: BrowserSetup

    var body: some View {
        Form {
            Section {
                Toggle(
                    "Take over downloads from browsers",
                    isOn: Binding(get: { @MainActor in setup.isOn }, set: { @MainActor in setup.setOn($0) })
                )
                .disabled(!setup.canRegister)
                if setup.isOn, setup.canRegister {
                    ForEach(setup.browsers) { browser in
                        LabeledContent(browser.name) {
                            Text(setup.isRegistered(with: browser) ? "Ready" : "Not registered")
                        }
                    }
                }
            } footer: {
                if let problem = setup.problem {
                    Text(problem)
                } else if !setup.canRegister {
                    Text("Move Libre Download Manager to your Applications folder first, then open it again.")
                } else if setup.isOn, setup.browsers.isEmpty {
                    Text("No supported browser was found.")
                }
            }

            Section("Chrome, Chromium, Edge, Brave, Vivaldi, Arc") {
                Text(
                    """
                    1. Open the extensions page of the browser and turn on developer mode.
                    2. Click the button below. The Finder shows a folder named “extension”.
                    3. Drag this folder onto the extensions page.
                    """)
                Button("Show Extension in Finder", action: showExtension)
            }

            Section("Firefox") {
                Text(
                    """
                    Open “about:debugging”, choose “This Firefox”, click “Load Temporary Add-on” and select \
                    “manifest.json” in the same folder. Firefox forgets the extension when it is closed, \
                    because it is not signed by Mozilla yet.
                    """)
                Link("Ways to Keep It", destination: AppLinks.firefox)
            }
        }
        .formStyle(.grouped)
        .onAppear { setup.update() }
    }

    private func showExtension() {
        if let folder = BrowserSetup.extensionFolder {
            NSWorkspace.shared.activateFileViewerSelecting([folder])
        }
    }
}
