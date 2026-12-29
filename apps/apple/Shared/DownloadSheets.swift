import LdmKit
import SwiftUI

/// The small questions about downloads that need an answer before something can happen.
enum DownloadSheet: Identifiable {
    case limit(SpeedLimitForm)
    case name(NameForm)
    case link(LinkForm)
    case start(StartForm)
    case login(LoginFields)
    #if os(iOS)
        case folder(FolderForm)
    #endif

    var id: String {
        switch self {
        case .limit: "limit"
        case .name: "name"
        case .link: "link"
        case .start: "start"
        case .login: "login"
        #if os(iOS)
            case .folder: "folder"
        #endif
        }
    }
}

extension View {
    func sheets(of host: any DownloadHost, _ sheet: Binding<DownloadSheet?>) -> some View {
        self.sheet(item: sheet) { sheet in
            #if os(macOS)
                DownloadSheetView(sheet: sheet, downloads: host.downloads)
                    .frame(width: 400)
                    .fixedSize(horizontal: false, vertical: true)
            #else
                NavigationStack {
                    DownloadSheetView(sheet: sheet, downloads: host.downloads)
                        .navigationBarTitleDisplayMode(.inline)
                }
                .presentationDetents([.medium, .large])
            #endif
        }
    }
}

struct DownloadSheetView: View {
    let sheet: DownloadSheet
    let downloads: DownloadsModel

    var body: some View {
        switch sheet {
        case .limit(let form): SpeedLimitView(form: form, apply: downloads.setSpeedLimit)
        case .name(let form): NameView(form: form, downloads: downloads)
        case .link(let form): LinkView(form: form, downloads: downloads)
        case .start(let form): StartView(form: form, downloads: downloads)
        case .login(let fields):
            LoginView(fields: fields, logins: Logins(engine: downloads.engine)) {
                if let id = fields.download { downloads.perform(.resume, on: [id]) }
            }
        #if os(iOS)
            case .folder(let form): FolderView(form: form, downloads: downloads)
        #endif
        }
    }
}

/// Fields with a button that may fail. The sheet stays open then and says why.
struct QuestionForm<Fields: View>: View {
    let title: LocalizedStringKey
    let confirm: LocalizedStringKey
    var canConfirm = true
    /// Throws a sentence for the user.
    let action: @MainActor () async throws(EngineError) -> Void
    @ViewBuilder let fields: Fields

    @State private var error: String?
    @State private var isBusy = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Form {
            fields
            if let error {
                Label(error, systemImage: "exclamationmark.triangle.fill")
                    .symbolRenderingMode(.multicolor)
                    .textSelection(.enabled)
            }
        }
        .formStyle(.grouped)
        .disabled(isBusy)
        .navigationTitle(title)
        .onSubmit(run)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Cancel", role: .cancel) { dismiss() }
            }
            ToolbarItem(placement: .confirmationAction) {
                Button(confirm, action: run).disabled(!canConfirm || isBusy)
            }
        }
    }

    private func run() {
        guard canConfirm, !isBusy else { return }
        isBusy = true
        Task {
            do throws(EngineError) {
                try await action()
                dismiss()
            } catch {
                self.error = error.message
            }
            isBusy = false
        }
    }
}

struct NameForm {
    let id: DownloadID
    let old: String
    var name: String

    init(_ download: Download) {
        id = download.id
        old = download.filename
        name = old
    }

    var isNew: Bool { !name.allSatisfy(\.isWhitespace) && name != old }
}

private struct NameView: View {
    @State var form: NameForm
    let downloads: DownloadsModel
    @FocusState private var isEditing: Bool

    var body: some View {
        QuestionForm(title: "Rename", confirm: "Rename", canConfirm: form.isNew) { () async throws(EngineError) in
            try await downloads.rename(form.id, to: form.name.trimmingCharacters(in: .whitespaces))
        } fields: {
            Section {
                TextField("Name", text: $form.name, axis: .vertical)
                    .lineLimit(1...4)
                    .labelsHidden()
                    .autocorrectionDisabled()
                    .focused($isEditing)
                    .onSubmitOfLongField($form.name)
            } header: {
                Text("New name of the file")
            }
        }
        .onAppear { isEditing = true }
    }
}

extension View {
    /// Return would start a new line in a field that grows with its text.
    fileprivate func onSubmitOfLongField(_ text: Binding<String>) -> some View {
        onChange(of: text.wrappedValue) { _, new in
            if new.contains(where: \.isNewline) { text.wrappedValue = new.filter { !$0.isNewline } }
        }
    }
}

struct LinkForm {
    let id: DownloadID
    let filename: String
    var link = ""

    init(_ download: Download) {
        id = download.id
        filename = download.filename
    }

    var isComplete: Bool { Links.isLink(link.trimmingCharacters(in: .whitespacesAndNewlines)) }
}

private struct LinkView: View {
    @State var form: LinkForm
    let downloads: DownloadsModel
    @FocusState private var isEditing: Bool

    var body: some View {
        QuestionForm(title: "New Link", confirm: "Continue", canConfirm: form.isComplete) {
            () async throws(EngineError) in
            try await downloads.renew(form.id, with: form.link.trimmingCharacters(in: .whitespacesAndNewlines))
        } fields: {
            Section {
                HStack {
                    TextField("Link", text: $form.link, prompt: Text(verbatim: "https://"))
                        .labelsHidden()
                        .linkField()
                        .focused($isEditing)
                    PasteButton(payloadType: String.self) { texts in
                        if let link = texts.first { form.link = link.trimmingCharacters(in: .whitespacesAndNewlines) }
                    }
                    .labelStyle(.iconOnly)
                }
            } header: {
                Text("New link for “\(form.filename)”").lineLimit(2).truncationMode(.middle)
            } footer: {
                Text("If it leads to the same file, the download goes on where it was")
            }
        }
        .onAppear { isEditing = true }
    }
}

struct StartForm {
    let ids: Set<DownloadID>
    let title: String
    /// There is a plan already.
    let isPlanned: Bool
    var time: Date

    init?(_ downloads: [Download]) {
        guard let first = downloads.first else { return nil }
        ids = Set(downloads.map(\.id))
        title = downloads.count == 1 ? first.filename : "\(downloads.count) downloads"
        let planned = downloads.compactMap(\.startAt).first
        isPlanned = planned != nil
        time = planned.map { max($0, .now) } ?? StartTime.suggestion()
    }
}

private struct StartView: View {
    @State var form: StartForm
    let downloads: DownloadsModel
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        QuestionForm(title: form.isPlanned ? "Change Time" : "Start Later", confirm: "Start Then") {
            () async throws(EngineError) in
            downloads.setStart(of: form.ids, at: form.time)
        } fields: {
            Section {
                StartTimePicker(time: $form.time)
                if form.isPlanned {
                    Button("Start Now") {
                        downloads.perform(.startNow, on: form.ids)
                        dismiss()
                    }
                }
            } header: {
                Text(form.title).lineLimit(1).truncationMode(.middle)
            } footer: {
                StartTimeFooter()
            }
        }
    }
}

struct StartTimePicker: View {
    @Binding var time: Date

    var body: some View {
        DatePicker("Start", selection: $time, in: Date.now..., displayedComponents: [.date, .hourAndMinute])
    }
}

/// Phones end or suspend apps, and nothing of ours can wake them.
struct StartTimeFooter: View {
    var body: some View {
        #if os(iOS)
            Text("Starts when this app is open at that time, or as soon as you open it later")
        #else
            Text("The app need not be open. If the Mac sleeps at that time, it starts afterwards")
        #endif
    }
}

struct LoginView: View {
    @State var fields: LoginFields
    let logins: Logins
    var saved: @MainActor () -> Void = {}
    @FocusState private var focus: Field?

    private enum Field {
        case site
        case name
    }

    var body: some View {
        QuestionForm(title: "Login", confirm: "Save", canConfirm: fields.isComplete) { () async throws(EngineError) in
            if await logins.save(fields) { return saved() }
            throw EngineError(logins.error ?? "The login was not saved")
        } fields: {
            Section {
                TextField("Site", text: $fields.host, prompt: Text(verbatim: "files.example.org"))
                    .linkField()
                    .focused($focus, equals: .site)
                TextField("Name", text: $fields.username)
                    .autocorrectionDisabled()
                    #if os(iOS)
                        .textInputAutocapitalization(.never)
                    #endif
                    .focused($focus, equals: .name)
                SecureField("Password", text: $fields.password)
            } footer: {
                Text("Sent only to this site. The password cannot be shown again")
            }
        }
        .onAppear { focus = fields.host.isEmpty ? .site : .name }
    }
}

extension View {
    /// For addresses, which are no words of any language.
    func linkField() -> some View {
        autocorrectionDisabled()
            #if os(iOS)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
            #endif
    }
}
