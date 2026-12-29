import LdmKit
import SwiftUI

@MainActor
struct Scenes {
    let app: AppModel
    let settings: EngineSettings
    let studio: Studio

    private func form(_ links: String..., change: (AddForm) -> Void = { _ in }) -> AddForm {
        let form = AddForm(engine: app.engine, settings: settings, offer: Offer(links: links))
        change(form)
        return form
    }

    private func addView(_ form: AddForm) -> some View { AddView(form: form, done: { _ in }, reveal: { _ in }) }

    private func settingsView<Rows: View>(
        @ViewBuilder _ rows: @escaping (SettingsEditor) -> Rows
    ) -> some View {
        EngineSettingsForm(downloads: app.downloads, rows: rows).frame(width: 700)
    }

    private func item(_ matches: (Download) -> Bool) -> DownloadItem? {
        app.downloads.list.items.first { matches($0.base) }
    }

    /// The programs for videos are missing.
    func takeEmpty() {
        let video = form("https://www.youtube.com/watch?v=x")
        studio.add("empty", width: 900, height: 560, title: "Downloads") { MainView(app: app) }
        studio.add("add-programs", width: 520) { addView(video) }
        studio.add("settings-videos-missing", width: 700, height: 620) {
            settingsView { VideoSettings(editor: $0, engine: app.engine) }
        }
        studio.wait(4)
        studio.develop()
    }

    func takeEveryday() {
        let list = app.downloads.list
        app.panel = .none
        studio.add("list", width: 720, height: 900, title: "Downloads") { MainView(app: app) }
        studio.add("list-narrow", width: 380, height: 700, title: "Downloads") { MainView(app: app) }

        let details: [(String, (Download) -> Bool)] = [
            ("expired", { $0.needsNewLink }), ("page", { $0.isPage }), ("unpacked", { $0.unpacked != nil }),
            ("planned", { $0.startAt != nil }), ("processing", { $0.state == .processing }),
            ("video", { $0.kind == .media && $0.state == .downloading }),
        ]
        for (name, matches) in details {
            guard let item = item(matches) else { continue }
            studio.add("details-\(name)", width: 420, height: 640) { DetailsView(item: item, host: app) }
        }

        studio.add("add", width: 520) { addView(form()) }
        let video = form("https://www.youtube.com/watch?v=x")
        studio.add("add-video", width: 520) { addView(video) }
        let playlist = form("https://www.youtube.com/watch?v=x&list=demo")
        studio.add("add-playlist", width: 520, height: 700) { addView(playlist) }
        let many = form("https://files.example.org/photos/[001-120].jpg", "https://youtu.be/one") {
            $0.text += "\nthanks"
        }
        studio.add("add-many", width: 520) { addView(many) }
        let page = form("https://example.org/lectures/today")
        studio.add("add-page", width: 520) { addView(page) }
        let login = form("https://youtu.be/login")
        studio.add("add-login", width: 520) { addView(login) }
        let options = form("https://files.example.org/data.zip") { $0.startsLater = true }
        studio.add("add-options", width: 520, height: 420) {
            Form { MoreOptions(form: options) }.formStyle(.grouped)
        }

        let links = PageForm(engine: app.engine, settings: settings, address: "https://example.org/course")
        links.look()
        studio.add("page", width: 620, height: 620) { PageView(form: links, done: { _ in }) }

        studio.add("settings-general", width: 700, height: 900) {
            settingsView { GeneralSettings(editor: $0, app: app) }
        }
        studio.add("settings-downloads", width: 700, height: 660) { settingsView { DownloadSettings(editor: $0) } }
        studio.add("settings-videos", width: 700, height: 620) {
            settingsView { VideoSettings(editor: $0, engine: app.engine) }
        }
        studio.add("settings-network", width: 700, height: 900) {
            settingsView { editor in
                ProxySettingsRows(editor: editor)
                LoginSettings(engine: app.engine)
                MirrorSettings(editor: editor)
            }
        }
        studio.add("settings-torrents", width: 700, height: 620) { settingsView { TorrentSettings(editor: $0) } }

        let sheets: [(String, DownloadSheet?)] = [
            ("rename", list.items.first.map { .name(NameForm($0.base)) }),
            ("link", item { $0.needsNewLink }.map { .link(LinkForm($0.base)) }),
            ("start", item { $0.startAt != nil }.flatMap { StartForm([$0.base]) }.map { .start($0) }),
            ("login", .login(LoginFields(host: "files.example.org"))),
        ]
        for case (let name, let sheet?) in sheets {
            studio.add("sheet-\(name)", width: 400) {
                DownloadSheetView(sheet: sheet, downloads: app.downloads)
                    .frame(width: 400)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        studio.add("sheet-category", width: 440) {
            CategoryView(
                fields: CategoryFields(settings.categories[0]),
                editor: SettingsEditor(engine: app.engine, settings: settings)
            )
            .frame(width: 440)
            .fixedSize(horizontal: false, vertical: true)
        }
        studio.wait(3)
        links.filter = .category("document")
        links.chooseVisible(true)
        studio.wait(1)
        studio.develop()

        // With every plan there is.
        if let expired = item({ $0.needsNewLink }) { app.downloads.awaitLink(expired.id, true) }
        app.downloads.isSlowNow = true
        let editor = SettingsEditor(engine: app.engine, settings: settings)
        editor.slowNow = true
        editor.slowHours.isOn = true
        editor.downloadHours = TimeWindow(isOn: true, from: 22 * 60, to: 7 * 60)
        app.downloads.whenDone = .shutDown
        studio.wait(1)
        app.clipboard.isOn = true
        app.clipboard.considerHidden()
        app.panel = .none
        studio.add("statistics", width: 440, height: 900) { StatisticsView(host: app) }
        studio.add("plans", width: 1040, height: 720, title: "Downloads") { MainView(app: app) }
        studio.add("settings-speed", width: 700, height: 720) { settingsView { SpeedSettings(editor: $0) } }
        studio.wait(3)
        studio.develop()
    }
}
