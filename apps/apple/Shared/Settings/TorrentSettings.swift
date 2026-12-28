import LdmKit
import SwiftUI

struct TorrentSettings: View {
    @Bindable var editor: SettingsEditor

    var body: some View {
        Section {
            SpeedLimitRows(title: "Limit upload speed", limit: $editor.uploadLimit, commit: editor.applyLimits)
        } footer: {
            Text("Applies to everything that torrents send to others")
        }
        Section {
            NumberRow(value: $editor.seedRatio, range: EngineSettings.seedRatioRange, step: 25) {
                Text("Send back, in percent")
                Text("Part of its size that a torrent sends to others before it stops. With 0 it stops at once")
            }
            CommittedField(value: String(editor.torrentPort), prompt: "0", commit: setPort) {
                Text("Incoming port")
                Text("Where others connect to. 0 chooses a free one")
            }
            .monospacedDigit()
            #if os(iOS)
                .keyboardType(.numberPad)
            #endif
            Toggle(isOn: $editor.usesUPnP) {
                Text("Ask the router to let others in")
                Text("More people can connect to you, which often makes torrents faster")
            }
        }
        Section {
            Toggle(isOn: $editor.usesMoreTrackers) {
                Text("Ask more trackers")
                Text("Finds more people for public torrents. The lists are fetched once a day")
            }
            if editor.usesMoreTrackers {
                AddressRows(editor: editor, list: .trackers, prompt: "New list of trackers")
            }
        }
    }

    /// Only a finished number is used, because the engine opens the port at once.
    private func setPort(_ text: String) -> String? {
        guard let port = Int(text), EngineSettings.portRange.contains(port) else { return String(editor.torrentPort) }
        editor.torrentPort = port
        return nil
    }
}
