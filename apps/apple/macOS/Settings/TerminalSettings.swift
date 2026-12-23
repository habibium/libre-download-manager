import LdmDaemon
import SwiftUI

struct TerminalSettings: View {
    let setup: TerminalSetup

    var body: some View {
        Form {
            Section {
                LabeledContent {
                    switch setup.status {
                    case .missing:
                        Button("Install", action: setup.install)
                            .disabled(!setup.canInstall)
                    case .installed:
                        Button("Remove", action: setup.remove)
                    case .taken:
                        EmptyView()
                    }
                } label: {
                    Text("Command “ldm”")
                    Text("Does the same as this app in the terminal. Try “ldm --help”.")
                }
            } footer: {
                VStack(alignment: .leading, spacing: 8) {
                    if let explanation { Text(explanation) }
                    if case .installed(let link) = setup.status, !CommandLineTool.isOnSearchPath(link) {
                        SearchPathHint()
                    }
                }
            }
        }
        .formStyle(.grouped)
        .onAppear { setup.repair() }
    }

    private var explanation: String? {
        if let problem = setup.problem { return problem }
        if !setup.canInstall {
            return "Move Libre Download Manager to your Applications folder first, then open it again."
        }
        switch setup.status {
        case .missing: return nil
        case .installed(let link): return "Installed as \(link.path)"
        case .taken(let other): return "Another program is already installed as \(other.path)"
        }
    }
}

private struct SearchPathHint: View {
    private var command: String {
        #"echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zprofile"#
    }

    var body: some View {
        Text("If the terminal does not find it, run this once and open a new terminal window:")
        HStack {
            Text(command)
                .font(.callout.monospaced())
                .textSelection(.enabled)
            Button("Copy", systemImage: "doc.on.doc") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(command, forType: .string)
            }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .help("Copy")
        }
    }
}
