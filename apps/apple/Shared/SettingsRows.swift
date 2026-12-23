import LdmKit
import SwiftUI

/// How many downloads run, and how patient they are.
struct QueueRows: View {
    @Bindable var editor: SettingsEditor

    var body: some View {
        NumberRow(value: $editor.maxConcurrent, range: EngineSettings.concurrentRange) {
            Text("Simultaneous downloads")
            Text("Further downloads wait in the queue")
        }
        NumberRow(value: $editor.maxRetries, range: EngineSettings.retryRange) {
            Text("Retries")
            Text("Attempts without progress before a download fails")
        }
    }
}

struct SpeedSettings: View {
    @Bindable var editor: SettingsEditor

    var body: some View {
        Section {
            NumberRow(value: $editor.connections, range: EngineSettings.connectionRange) {
                Text("Connections per download")
                Text("More can be faster, but some servers allow only a few")
            }
        }
        Section {
            SpeedLimitRows(title: "Limit download speed", limit: $editor.limit, commit: editor.applyLimits)
        } footer: {
            Text("Applies to all downloads together")
        }
    }
}

struct MirrorSettings: View {
    @Bindable var editor: SettingsEditor
    @State private var address = ""

    var body: some View {
        Section {
            Toggle(isOn: $editor.usesMirrors) {
                Text("Use mirrors")
                Text("Fetches parts from several servers at once, if the published checksum can prove the result")
            }
        }
        Section {
            ForEach(Array(editor.proxies.enumerated()), id: \.element) { index, proxy in
                HStack {
                    Text(proxy).lineLimit(1).truncationMode(.middle)
                    Spacer()
                    Button("Remove \(proxy)", systemImage: "minus.circle") { editor.removeProxies(at: [index]) }
                        .labelStyle(.iconOnly)
                        .buttonStyle(.borderless)
                        .help("Remove")
                }
            }
            .onMove { editor.moveProxies(from: $0, to: $1) }
            if editor.canAddProxy {
                HStack {
                    TextField("New proxy", text: $address, prompt: Text(verbatim: "https://"))
                        .labelsHidden()
                        .autocorrectionDisabled()
                        #if os(iOS)
                            .keyboardType(.URL)
                            .textInputAutocapitalization(.never)
                        #endif
                        .onSubmit(add)
                    Button("Add", action: add).disabled(address.isEmpty)
                }
            }
            if !editor.hasUsualProxies {
                Button("Restore Defaults", action: editor.restoreProxies)
            }
        } header: {
            Text("GitHub proxies")
        } footer: {
            Text("These services pass on public files of GitHub and count as mirrors of them")
        }
        .disabled(!editor.usesMirrors)
    }

    private func add() {
        if editor.addProxy(address) { address = "" }
    }
}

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
            PortRow(editor: editor)
            Toggle(isOn: $editor.usesUPnP) {
                Text("Ask the router to let others in")
                Text("More people can connect to you, which often makes torrents faster")
            }
        }
    }
}

/// Only a finished number is used, because the engine opens the port at once.
private struct PortRow: View {
    let editor: SettingsEditor
    @State private var text = ""
    @FocusState private var isEditing: Bool

    var body: some View {
        LabeledContent {
            TextField("Incoming port", text: $text, prompt: Text(verbatim: "0"))
                .labelsHidden()
                .multilineTextAlignment(.trailing)
                .monospacedDigit()
                .frame(width: 80)
                #if os(iOS)
                    .keyboardType(.numberPad)
                #endif
                .focused($isEditing)
                .onSubmit(apply)
        } label: {
            Text("Incoming port")
            Text("Where others connect to. 0 chooses a free one")
        }
        .onChange(of: editor.torrentPort, initial: true) { text = String(editor.torrentPort) }
        .onChange(of: isEditing) { if !isEditing { apply() } }
        .onDisappear {
            apply()
            Task { await editor.flush() }
        }
    }

    private func apply() {
        if let port = Int(text), EngineSettings.portRange.contains(port) {
            editor.torrentPort = port
        } else {
            text = String(editor.torrentPort)
        }
    }
}

/// A whole number to step through, on the Mac also to type.
struct NumberRow<Label: View>: View {
    @Binding var value: Int
    let range: ClosedRange<Int>
    var step = 1
    @ViewBuilder let label: Label

    var body: some View {
        #if os(iOS)
            Stepper(value: $value, in: range, step: step) {
                LabeledContent {
                    Text(value, format: .number)
                } label: {
                    label
                }
            }
        #else
            Stepper(
                value: $value.floating, in: Double(range.lowerBound)...Double(range.upperBound),
                step: Double(step), format: .number.precision(.fractionLength(0))
            ) {
                label
            }
        #endif
    }
}

extension Int {
    /// Only floating-point numbers can be typed into a stepper.
    fileprivate var floating: Double {
        get { Double(self) }
        set { self = Int(newValue) }
    }
}

extension View {
    /// Shows changes made elsewhere, and saves the last ones made here when the view closes.
    func followsSettings(of downloads: DownloadsModel, in editor: SettingsEditor) -> some View {
        modifier(SettingsFollower(downloads: downloads, editor: editor))
    }
}

private struct SettingsFollower: ViewModifier {
    let downloads: DownloadsModel
    @Bindable var editor: SettingsEditor

    func body(content: Content) -> some View {
        content
            .onChange(of: downloads.settings) { _, settings in
                if let settings { editor.follow(settings) }
            }
            .onDisappear {
                editor.applyLimits()
                Task { await editor.flush() }
            }
            .alert(editor.error ?? "", isPresented: $editor.error.isPresent) {
                Button("OK") {}
            }
    }
}
