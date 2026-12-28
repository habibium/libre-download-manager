import AppKit
import LdmKit
import SwiftUI

/// The video or list of videos behind the link, and what can be chosen about it.
struct VideoSection: View {
    @Bindable var video: VideoDraft

    var body: some View {
        switch video.progress {
        case .looking:
            Section {
                HStack(spacing: 10) {
                    ProgressView().controlSize(.small).accessibilityHidden(true)
                    Text("Looking for the video…")
                }
            }
        case .needsPrograms:
            Section { ProgramsNeeded(video: video) }
        case .failed(let error):
            Section {
                VStack(alignment: .leading, spacing: 8) {
                    Label(error.message, systemImage: "exclamationmark.triangle.fill")
                        .symbolRenderingMode(.multicolor)
                        .textSelection(.enabled)
                    if let hint = hint(on: error) {
                        Text(hint).font(.callout).foregroundStyle(.secondary)
                    }
                    if error.kind != .noMedia {
                        Button("Try Again") { Task { await video.look() } }
                    }
                }
            }
        case .ready:
            Section {
                VideoHeader(video: video)
                VideoChoices(video: video)
                if let improvement = video.programs.tools?.improvement {
                    MoreFromPrograms(video: video, improvement: improvement)
                }
            }
            if video.isList { VideoList(video: video) }
        }
    }

    private func hint(on error: EngineError) -> String? {
        switch error.kind {
        case .needsLogin:
            "Log in to the site in the browser and start the download there, with the extension of this app."
        case .noMedia: "“Add” saves the page itself."
        default: nil
        }
    }
}

/// Nothing is fetched before somebody has read this and agreed.
private struct ProgramsNeeded: View {
    let video: VideoDraft

    var body: some View {
        if let tools = video.programs.tools {
            VStack(alignment: .leading, spacing: 8) {
                if let progress = tools.progress {
                    ProgressView(value: progress) {
                        Text("Getting the programs for videos, \(Format.percent(progress))").monospacedDigit()
                    }
                } else {
                    Text(tools.request).fixedSize(horizontal: false, vertical: true)
                    if let error = video.programs.error {
                        Label(error, systemImage: "exclamationmark.triangle.fill").symbolRenderingMode(.multicolor)
                    }
                    Button("Get Them") { Task { await video.getPrograms() } }
                }
            }
        } else if let error = video.programs.error {
            Label(error, systemImage: "exclamationmark.triangle.fill").symbolRenderingMode(.multicolor)
        } else {
            ProgressView().controlSize(.small).accessibilityLabel("Looking for the programs for videos")
        }
    }
}

/// Videos work, but not as well as they could.
private struct MoreFromPrograms: View {
    let video: VideoDraft
    let improvement: String

    var body: some View {
        if let progress = video.programs.tools?.progress {
            ProgressView(value: progress) {
                Text("Getting the programs for videos, \(Format.percent(progress))").monospacedDigit()
            }
        } else {
            LabeledContent {
                if let label = video.programs.tools?.installLabel {
                    Button(label) { Task { await video.getPrograms() } }
                }
            } label: {
                Text(improvement).font(.callout).fixedSize(horizontal: false, vertical: true)
                if let error = video.programs.error { Text(error) }
            }
        }
    }
}

private struct VideoHeader: View {
    let video: VideoDraft

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            picture
                .frame(width: 128, height: 72)
                .clipShape(.rect(cornerRadius: 6))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(video.preview?.title ?? "").font(.headline).lineLimit(3).textSelection(.enabled)
                Text(video.facts).font(.callout).foregroundStyle(.secondary).lineLimit(2)
            }
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private var picture: some View {
        if let image = video.picture.flatMap(NSImage.init(data:)) {
            Image(nsImage: image).resizable().aspectRatio(contentMode: .fill)
        } else {
            Image(systemName: video.isList ? "rectangle.stack" : "film")
                .font(.title)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(.quaternary.opacity(0.6))
        }
    }
}

private struct VideoChoices: View {
    @Bindable var video: VideoDraft
    @State private var showsSubtitles = false

    var body: some View {
        Picker("Quality", selection: $video.quality) {
            ForEach(video.qualities, id: \.self) { Text(video.title(of: $0)).tag($0) }
        }
        if video.quality.hasPicture {
            Toggle(isOn: $video.playsEverywhere) {
                Text("Plays everywhere (MP4)")
                Text("Also on televisions and older devices")
            }
            if let subtitles = video.preview?.subtitles, !subtitles.isEmpty {
                LabeledContent("Subtitles") {
                    Button(video.subtitleSummary) { showsSubtitles = true }
                        .popover(isPresented: $showsSubtitles, arrowEdge: .bottom) {
                            SubtitleList(video: video, subtitles: subtitles)
                        }
                }
            }
        }
    }
}

/// Some sites have more than a hundred.
private struct SubtitleList: View {
    private static let few = 12

    @Bindable var video: VideoDraft
    let subtitles: [Subtitle]
    @State private var search = ""

    var body: some View {
        let wanted = search.trimmingCharacters(in: .whitespaces)
        let shown = subtitles.filter {
            wanted.isEmpty || $0.title.localizedCaseInsensitiveContains(wanted)
                || $0.language.localizedCaseInsensitiveContains(wanted)
        }
        VStack(alignment: .leading, spacing: 10) {
            if subtitles.count > Self.few {
                TextField("Search", text: $search, prompt: Text("Search")).textFieldStyle(.roundedBorder)
            }
            LongRows(count: max(shown.count, 1), most: 260) {
                ForEach(shown) { subtitle in
                    CheckRow(
                        title: subtitle.title, isOn: video.subtitles.contains(subtitle.language),
                        toggle: { video.toggle(subtitle) }
                    ) {
                        if subtitle.isAutomatic { Text("Automatic") }
                    }
                }
            }
        }
        .padding(14)
        .frame(width: 260)
    }
}

private struct VideoList: View {
    let video: VideoDraft

    var body: some View {
        Section {
            LongRows(count: video.preview?.entries.count ?? 0) {
                ForEach(Array((video.preview?.entries ?? []).enumerated()), id: \.offset) { index, entry in
                    CheckRow(title: entry.title, isOn: video.chosen.contains(index), toggle: { video.toggle(index) }) {
                        if let duration = entry.duration { Text(Format.playingTime(duration)) }
                    }
                }
            }
        } header: {
            HStack {
                Text(video.listSummary)
                Spacer()
                ChooseAllButtons(choose: video.chooseAll).controlSize(.small)
            }
        }
    }
}
