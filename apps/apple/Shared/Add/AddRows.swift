import LdmKit
import SwiftUI

/// Something is wrong with what was entered.
struct FormErrorRow: View {
    let form: AddForm

    var body: some View {
        if let error = form.error {
            Label(error, systemImage: "exclamationmark.triangle.fill")
                .symbolRenderingMode(.multicolor)
                .textSelection(.enabled)
                .accessibilityIdentifier("error")
        }
    }
}

/// The torrents among the links and files, each with its files to choose from.
struct TorrentSections: View {
    let form: AddForm

    var body: some View {
        ForEach(form.torrents) { TorrentSection(torrent: $0, form: form) }
    }
}

private struct TorrentSection: View {
    @Bindable var torrent: TorrentDraft
    let form: AddForm

    var body: some View {
        Section {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(torrent.name).fontWeight(.semibold).lineLimit(2).truncationMode(.middle)
                    Text(torrent.summary).font(.callout).foregroundStyle(.secondary)
                }
                Spacer(minLength: 8)
                if torrent.progress == .looking { ProgressView().controlSize(.small).accessibilityHidden(true) }
                Button("Remove \(torrent.name)", systemImage: "xmark.circle") { form.remove(torrent) }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    .help("Remove")
            }
            if torrent.files.count > 1 {
                FileRows(
                    tree: torrent.files, toggle: { torrent.files.toggle($0) },
                    toggleOpen: { torrent.files.toggleOpen($0) })
            }
        } footer: {
            #if os(iOS)
                Text("Torrents only run while this app is open")
            #endif
        }
    }
}

struct PriorityRow: View {
    @Bindable var form: AddForm

    var body: some View {
        Picker(selection: $form.priority) {
            ForEach(DownloadPriority.allCases, id: \.self) { Text($0.title).tag($0) }
        } label: {
            Text("Priority")
            Text("High ones start first and get most of a limited speed")
        }
        .pickerStyle(.menu)
    }
}

/// What most downloads do well without.
struct MoreOptions: View {
    @Bindable var form: AddForm

    var body: some View {
        if form.takesName {
            OptionField(title: "File name", text: $form.filename)
        }
        Toggle("Start later", isOn: $form.startsLater)
        if form.startsLater {
            StartTimePicker(time: $form.startTime)
            StartTimeFooter().font(.callout).foregroundStyle(.secondary)
        } else {
            Toggle("Start paused", isOn: $form.startsPaused)
        }
        if form.canUnpack {
            Toggle(isOn: $form.unpacks) {
                Text("Unpack")
                Text("Archives go into a folder next to them when they are complete")
            }
        }
        if form.takesConnections {
            NumberRow(value: $form.connections, range: EngineSettings.connectionRange) {
                Text("Connections")
            }
        }
        SpeedLimitRows(limit: $form.limit)
        if form.isSingleFile {
            OptionField(title: "Checksum", text: $form.checksum)
            if let hint = form.checksumHint {
                Label(
                    hint.isValid ? "\(hint.text), compared when the file is complete" : hint.text,
                    systemImage: hint.isValid ? "checkmark.seal" : "exclamationmark.triangle"
                )
                .font(.callout)
                .foregroundStyle(.secondary)
            }
            OptionField(title: "Mirrors", text: $form.mirrors, isLong: true)
            Text("Other addresses of the same file, one per line. Parts come from all of them")
                .font(.callout)
                .foregroundStyle(.secondary)
        }
    }
}

private struct OptionField: View {
    let title: LocalizedStringKey
    @Binding var text: String
    var isLong = false

    var body: some View {
        LabeledContent(title) {
            TextField(title, text: $text, prompt: Text("Optional"), axis: isLong ? .vertical : .horizontal)
                .labelsHidden()
                .lineLimit(isLong ? 1...5 : 1...1)
                .multilineTextAlignment(.trailing)
                .autocorrectionDisabled()
                #if os(iOS)
                    .textInputAutocapitalization(.never)
                #endif
        }
    }
}
