import LdmKit
import SwiftUI

struct ProxySettingsRows: View {
    private enum Field {
        case address
        case name
        case password
        case bypass
    }

    @Bindable var editor: SettingsEditor
    @FocusState private var focus: Field?

    var body: some View {
        Section {
            Picker("Proxy", selection: $editor.proxy.mode) {
                ForEach(ProxyMode.allCases, id: \.self) { Text($0.title).tag($0) }
            }
            .pickerStyle(.menu)
            if editor.proxy.mode == .manual {
                TextField(
                    "Address", text: $editor.proxy.address, prompt: Text(verbatim: "socks5://proxy.example.org:1080")
                )
                .linkField()
                .focused($focus, equals: .address)
                TextField("Name", text: $editor.proxy.username, prompt: Text("Optional"))
                    .linkField()
                    .focused($focus, equals: .name)
                SecureField("Password", text: $editor.proxy.password, prompt: Text("Optional"))
                    .focused($focus, equals: .password)
                TextField(
                    "Reached directly", text: $editor.proxy.bypass, prompt: Text(verbatim: "example.org, 10.0.0.1")
                )
                .linkField()
                .focused($focus, equals: .bypass)
                Toggle(isOn: $editor.proxy.skipsLocalNetwork) {
                    Text("Reach the local network directly")
                    Text("Such as the router, or a drive in your home")
                }
            }
        } footer: {
            if editor.proxy.mode == .manual {
                Text("HTTP, HTTPS and SOCKS5. Sites that are reached directly are separated by commas")
            }
        }
        .onSubmit(apply)
        .onChange(of: focus) { old, _ in if old != nil { apply() } }
        .onChange(of: editor.proxy.mode) { apply() }
        .onChange(of: editor.proxy.skipsLocalNetwork) { apply() }
    }

    /// An address that is still missing is no mistake yet.
    private func apply() {
        if editor.proxy.mode != .manual || !editor.proxy.address.isEmpty { editor.applyProxy() }
    }
}

struct LoginSettings: View {
    @State private var logins: Logins
    @State private var edited: LoginFields?

    init(engine: any Engine) {
        _logins = State(initialValue: Logins(engine: engine))
    }

    var body: some View {
        Section {
            ForEach(logins.all ?? []) { login in
                LoginRow(
                    login: login, edit: { edited = LoginFields(host: login.host, username: login.username) },
                    remove: { Task { await logins.remove(login.host) } })
            }
            Button("Add Login…") { edited = LoginFields() }
        } header: {
            Text("Logins")
        } footer: {
            Text("For servers that ask for a name and a password")
        }
        .task { await logins.load() }
        .sheet(item: $edited) { fields in
            #if os(macOS)
                LoginView(fields: fields, logins: logins)
                    .frame(width: 400)
                    .fixedSize(horizontal: false, vertical: true)
            #else
                NavigationStack { LoginView(fields: fields, logins: logins).navigationBarTitleDisplayMode(.inline) }
            #endif
        }
    }
}

private struct LoginRow: View {
    let login: Login
    let edit: @MainActor () -> Void
    let remove: @MainActor () -> Void

    var body: some View {
        #if os(iOS)
            Button(action: edit) {
                names.frame(maxWidth: .infinity, alignment: .leading).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityHint("Changes the login")
            .swipeActions {
                Button("Remove", systemImage: "trash", role: .destructive, action: remove)
            }
            .contextMenu {
                Button("Change…", systemImage: "pencil", action: edit)
                Button("Remove", systemImage: "trash", role: .destructive, action: remove)
            }
        #else
            HStack {
                names
                Spacer()
                Button("Change the login for \(login.host)", systemImage: "pencil", action: edit).help("Change")
                Button("Remove the login for \(login.host)", systemImage: "minus.circle", action: remove)
                    .help("Remove")
            }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
        #endif
    }

    private var names: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(login.host)
            Text(login.username).font(.callout).foregroundStyle(.secondary)
        }
        .lineLimit(1)
        .truncationMode(.middle)
        .accessibilityElement(children: .combine)
    }
}

struct MirrorSettings: View {
    @Bindable var editor: SettingsEditor

    var body: some View {
        Section {
            Toggle(isOn: $editor.usesMirrors) {
                Text("Use mirrors")
                Text("Fetches parts from several servers at once, if the published checksum can prove the result")
            }
        }
        Section {
            AddressRows(editor: editor, list: .proxies, prompt: "New proxy")
        } header: {
            Text("GitHub proxies")
        } footer: {
            Text("These services pass on public files of GitHub and count as mirrors of them")
        }
        .disabled(!editor.usesMirrors)
    }
}

/// Addresses that can be added, removed and arranged.
struct AddressRows: View {
    @Bindable var editor: SettingsEditor
    let list: AddressList
    let prompt: LocalizedStringKey
    @State private var address = ""

    var body: some View {
        ForEach(Array(editor[list].enumerated()), id: \.element) { index, item in
            HStack {
                Text(item).lineLimit(1).truncationMode(.middle).help(item)
                Spacer()
                Button("Remove \(item)", systemImage: "minus.circle") { editor.remove(at: [index], from: list) }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    .help("Remove")
            }
        }
        .onMove { editor.move(from: $0, to: $1, in: list) }
        if editor.canAdd(to: list) {
            HStack {
                TextField(prompt, text: $address, prompt: Text(verbatim: "https://"))
                    .labelsHidden()
                    .linkField()
                    .onSubmit(add)
                Button("Add", action: add).disabled(address.isEmpty)
            }
        }
        if !editor.isUsual(list) {
            Button("Restore Defaults") { editor.restore(list) }
        }
    }

    private func add() {
        if editor.add(address, to: list) { address = "" }
    }
}
