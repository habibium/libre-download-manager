import Foundation
import Testing

@testable import LdmKit

@MainActor
struct ManyLinksTests {
    let engine = FakeEngine()

    private func form(_ links: String...) -> AddForm {
        AddForm(engine: engine, settings: engine.settings, offer: Offer(links: links))
    }

    @Test func aPatternStandsForMany() async {
        let form = form("https://a.test/[1-3].zip")
        #expect(form.links.count == 1)
        #expect(await eventually { form.linkSummary == "3\u{a0}links" })
        #expect(!form.isSingleFile)
        form.unpacks = true
        form.startsLater = true
        form.startTime = Date.now + 3600
        #expect(await form.submit().added.count == 3)
        #expect(engine.requests.map(\.url).last == "https://a.test/3.zip")
        #expect(engine.requests.allSatisfy { $0.unpack == true && $0.startAt == form.startTime })
    }

    @Test func aQuickReturnWaitsForTheEngine() async {
        #expect(await form("https://a.test/[1-3].zip").submit().added.count == 3)
    }

    @Test func aTimeInThePastIsNow() async {
        let form = form("https://a.test/1.zip")
        form.startsLater = true
        form.startTime = .now - 60
        #expect(await form.submit().isDone)
        #expect(engine.requests.first?.startAt == nil)
    }

    @Test func linesWithoutALinkAreNamed() async {
        let form = form("https://a.test/1.zip")
        form.text += "\nnot a link"
        #expect(await eventually { form.linkHint == "One line has no link and is left out" })
        #expect(await form.submit().added.count == 1)
    }

    /// The engine explains it better.
    @Test func whatNobodyUnderstandsGoesToTheEngine() async {
        engine.refusals = ["add nonsense": "This is not a link"]
        let form = form()
        form.text = "nonsense"
        #expect(await !form.submit().isDone)
        #expect(form.error == "This is not a link")
    }

    @Test func filesGoIntoTheFolderOfTheirCategory() async {
        engine.settings.sortsIntoFolders = true
        let form = form("https://a.test/1.zip")
        #expect(await eventually { form.folderHint == "Into “Archives”" })
        form.text += "\nhttps://a.test/2.pdf"
        #expect(await eventually { form.folderHint == "Into the folders of the categories" })
        form.directory = "/elsewhere"
        #expect(form.folderHint == nil)
    }

    @Test func whatIsThereAlreadyIsAskedAbout() async {
        engine.known = ["https://a.test/1.zip": 7]
        let form = form("https://a.test/1.zip", "https://a.test/2.zip")
        async let first = form.submit()
        #expect(await eventually { form.adder.question != nil })
        #expect(form.adder.question?.message.contains("one of 2") == true)
        #expect(form.isBusy)
        form.adder.answer(again: true)
        #expect(await first == (true, [1, 2]))
        #expect(engine.requests.map(\.refusesKnown) == [true, true, false])
        #expect(form.adder.skipped == nil)

        async let second = form.submit()
        #expect(await eventually { form.adder.question != nil })
        form.adder.answer(again: false)
        #expect(await second == (true, [3]))
        #expect(form.adder.skipped == 7)

        // As with links from the share sheet.
        let silent = await form.submit(asks: false)
        #expect(silent == (false, [4]))
        #expect(form.text == "https://a.test/1.zip" && form.error?.contains("It is there") == true)
        form.text = "https://a.test/1.zip\nhttps://a.test/2.zip"

        async let third = form.submit()
        #expect(await eventually { form.adder.question != nil })
        form.abandon()
        #expect(await third.added == [5])
    }
}

@MainActor
struct PageFormTests {
    let engine = FakeEngine()
    let form: PageForm

    init() {
        engine.page = PageLinks(
            title: "Course",
            links: [
                FoundLink(url: "https://a.test/1.pdf", kind: .file, filename: "1.pdf", category: "document"),
                FoundLink(url: "https://a.test/2.zip", kind: .file, filename: "2.zip", category: "archive"),
                FoundLink(url: "https://a.test/about", kind: .page, label: "About us"),
                FoundLink(url: "https://video.test/3", kind: .media, label: "Lecture"),
                FoundLink(url: "https://a.test/4.pdf", kind: .file, filename: "4.pdf", category: "document"),
            ])
        form = PageForm(engine: engine, settings: engine.settings, address: "a.test/course")
    }

    @Test func offersWhatThePageHas() async {
        form.look()
        #expect(form.address == "https://a.test/course")
        #expect(await eventually { form.progress == .ready })
        #expect(form.folder == "Course")
        #expect(
            form.filters.map { form.title(of: $0.filter) } == [
                "All Files", "Documents", "Archives", "Pages With Videos", "Web Pages",
            ])
        #expect(form.filters.map(\.count) == [4, 2, 1, 1, 1])
        #expect(form.visible.map(\.link.title) == ["1.pdf", "2.zip", "Lecture", "4.pdf"])
        #expect(!form.canSubmit)

        form.filter = .category("document")
        form.chooseVisible(true)
        #expect(form.areAllVisibleChosen)
        form.filter = .files
        #expect(!form.areAllVisibleChosen)
        form.search = "lect"
        form.toggle(form.visible[0].id)
        #expect(form.summary == "3 of 5 chosen")
        form.folder = " Notes "
        #expect(await form.submit() == (true, [1, 2, 3]))
        #expect(engine.requests.map(\.url) == ["https://a.test/1.pdf", "https://video.test/3", "https://a.test/4.pdf"])
        #expect(engine.requests.allSatisfy { $0.folder == "Notes" && $0.referrer == "https://a.test/course" })
        #expect(engine.requests.map { $0.media != nil } == [false, true, false])
    }

    @Test func whatFailedStaysChosen() async {
        engine.refusals = ["add https://a.test/2.zip": "Full"]
        form.look()
        #expect(await eventually { form.progress == .ready })
        form.chooseVisible(true)
        #expect(await !form.submit().isDone)
        #expect(form.chosen == [1])
        #expect(form.error == "1 of 4 downloads could not be added:\n2.zip: Full")
    }

    @Test func problemsAreExplained() async {
        engine.refusals = ["page https://a.test/course": "The server answered 404 Not Found"]
        form.look()
        #expect(await eventually { form.progress == .failed("The server answered 404 Not Found") })
        form.address = "ftp://a.test"
        form.look()
        #expect(form.progress == .failed("Enter the address of a web page"))
        engine.page = PageLinks(title: "", links: [])
        form.address = "https://b.test"
        form.look()
        #expect(await eventually { form.progress == .failed("There are no links on this page") })
    }

    @Test func aPageWithNothingButPagesShowsThem() {
        form.show(PageLinks(title: "", links: [FoundLink(url: "https://b.test/x", kind: .page)]), of: "https://b.test/")
        #expect(form.filter == .pages && form.visible.count == 1)
        #expect(form.folder == "b.test")
    }
}

@MainActor
struct ClipboardTests {
    let engine = FakeEngine()
    let model: DownloadsModel
    let offers: ClipboardOffers
    let memory = ForgetfulDefaults()

    init() {
        offers = ClipboardOffers(memory: memory)
        model = DownloadsModel(engine: engine)
        var known = download(1, .completed)
        known.url = "https://a.test/known.zip"
        model.receive(.snapshot([known], engine.settings))
    }

    @Test func eachLinkIsOfferedOnce() async {
        #expect(offers.isNews(3) && !offers.isNews(3))
        await offers.consider("https://a.test/x.zip", for: model)
        #expect(offers.finding == .links(["https://a.test/x.zip"], title: "Link in the clipboard: x.zip"))
        #expect(offers.isNews(4))
        #expect(offers.finding == nil)
        await offers.consider("https://a.test/x.zip\n", for: model)
        #expect(offers.finding == nil)
        await offers.consider("https://a.test/[1-3].zip", for: model)
        #expect(offers.finding?.text == "3 links in the clipboard")
        offers.ignore(5)
        #expect(!offers.isNews(5) && offers.isNews(4))
        // The next start of the app sees the same clipboard.
        #expect(!ClipboardOffers(memory: memory).isNews(4))
    }

    @Test(arguments: [
        "see https://a.test/x.zip", "https://a.test/page", "https://a.test/known.zip", "secret", "",
    ])
    func othersAreLeftAlone(_ text: String) async {
        await offers.consider(text, for: model)
        #expect(offers.finding == nil)
    }

    @Test func videosAreOfferedWhereTheyWork() async {
        await offers.consider("https://video.test/1", for: model)
        #expect(offers.finding?.text == "Link to a video: video.test")
        let phone = DownloadsModel(engine: FakeEngine(.phone))
        let other = ClipboardOffers(memory: memory)
        await other.consider("https://video.test/1", for: phone)
        #expect(other.finding == nil)
    }

    @Test func canBeTurnedOff() async {
        offers.considerHidden()
        #expect(offers.finding == .hidden)
        offers.isOn = false
        #expect(offers.finding == nil)
        #expect(!offers.isNews(9))
        await offers.consider("https://a.test/x.zip", for: model)
        #expect(offers.finding == nil)
        #expect(!ClipboardOffers(memory: memory).isOn)
    }
}

struct FieldTests {
    @Test func proxiesComeApartAndTogether() throws {
        let stored = ProxySettings(
            mode: .manual, url: "socks5://a%40b:p%3A%2F%23@proxy.test:1080", bypass: ["<local>", "a.test", "10.0.0.1"])
        let fields = ProxyFields(stored)
        #expect(fields.address == "socks5://proxy.test:1080")
        #expect((fields.username, fields.password) == ("a@b", "p:/#"))
        #expect(fields.bypass == "a.test, 10.0.0.1" && fields.skipsLocalNetwork)
        #expect(try fields.settings() == stored)
        var other = fields
        other.skipsLocalNetwork = false
        #expect(try other.settings().bypass == ["a.test", "10.0.0.1"])
    }

    @Test func proxiesAreChecked() throws {
        var fields = ProxyFields(ProxySettings())
        #expect(try fields.settings() == ProxySettings())
        fields.mode = .manual
        #expect(throws: EngineError.self) { try fields.settings() }
        fields.address = "proxy.test:3128"
        #expect(try fields.settings().url == "http://proxy.test:3128")
        for wrong in ["ftp://proxy.test", "http://", "http://a b"] {
            fields.address = wrong
            #expect(throws: EngineError.self, "\(wrong)") { try fields.settings() }
        }
    }

    @Test func commandsAreSplitLikeInATerminal() {
        #expect(
            CommandFields.split(#"-a "VLC media player" '{file}' x\ y"#) == ["-a", "VLC media player", "{file}", "x y"])
        #expect(CommandFields.split(#""a \" b" "c\d" 'e\' "" "#) == ["a \" b", #"c\d"#, #"e\"#, ""])
        #expect(CommandFields.split("  ").isEmpty)
        let words = ["/bin/x", "a b", "", #"q"\"#, "'", "{file}"]
        #expect(CommandFields(words).words == words)
    }

    @Test func appsAreStartedByTheSystem() {
        var fields = CommandFields([])
        #expect(!fields.isOn && fields.words.isEmpty)
        fields.use(URL(filePath: "/Applications/VLC media player.app"))
        #expect(fields.words == ["/usr/bin/open", "-a", "/Applications/VLC media player.app", "{file}"])
        var plain = CommandFields([])
        plain.use(URL(filePath: "/usr/local/bin/scan"))
        #expect(plain.words == ["/usr/local/bin/scan", "{file}"])
        plain.isOn = false
        #expect(plain.words.isEmpty)
    }

    @Test func categoriesAreTidied() {
        var fields = CategoryFields()
        #expect(fields.isNew && fields.category == nil)
        fields.name = " CAD / 3D "
        fields.extensions = ".STEP, *.stl;step obj"
        #expect(
            fields.category
                == FileCategory(
                    id: fields.id, name: "CAD / 3D", folder: "CAD - 3D", extensions: ["step", "stl", "obj"]))
        #expect(CategoryFields.folder(for: "..") == "Other")
        let video = FileCategory.usual[0]
        #expect(CategoryFields(video).category == video)
        #expect(video.summary == "mp4, mkv, webm, mov, avi and 9 more")
    }

    @Test func sitesOfLogins() {
        func site(_ text: String) -> String? { LoginFields(host: text).site }
        #expect(site("Files.Example.org") == "files.example.org")
        #expect(site("https://ada:x@files.example.org:8443/dir?x=1") == "files.example.org:8443")
        #expect(site("") == nil && site("a b") == nil)
    }
}

@MainActor
struct SettingsListTests {
    let engine = FakeEngine()

    @Test func onlyOwnChangesAreSent() async {
        let editor = SettingsEditor(engine: engine, settings: engine.settings)
        editor.connections = 4
        // Somebody else changes something at the same time.
        engine.settings.maxConcurrent = 9
        editor.follow(engine.settings)
        #expect(editor.maxConcurrent == 3)
        await editor.flush()
        #expect(engine.changes == [SettingsChange { $0.connections = 4 }])
        #expect(editor.maxConcurrent == 9)
        editor.connections = 5
        editor.connections = 4
        await editor.flush()
        #expect(engine.changes.count == 1)
    }

    @Test func categoriesCanBeArranged() async {
        let editor = SettingsEditor(engine: engine, settings: engine.settings)
        var video = editor.categories[0]
        video.name = "Films"
        editor.save(video)
        editor.save(FileCategory(id: "own", name: "Own", folder: "Own", extensions: ["x"]))
        editor.moveCategories(from: [6], to: 0)
        editor.removeCategory("music")
        #expect(editor.categories.map(\.name) == ["Own", "Films", "Pictures", "Documents", "Programs", "Archives"])
        await editor.flush()
        #expect(engine.settings.categories.count == 6)
        #expect(!editor.hasUsualCategories)
        editor.restoreCategories()
        #expect(editor.hasUsualCategories)
    }

    @Test func typedFieldsCountOnceTheyAreComplete() async {
        let editor = SettingsEditor(engine: engine, settings: engine.settings)
        editor.proxy.mode = .manual
        editor.applyProxy()
        #expect(editor.error != nil)
        editor.proxy.address = "proxy.test:3128"
        editor.applyProxy()
        editor.slowLimit.text = "250k"
        editor.applyLimits()
        editor.command.use(URL(filePath: "/bin/true"))
        editor.applyCommand()
        #expect(editor.add("https://a.test/list.txt", to: .trackers))
        await editor.flush()
        #expect(engine.settings.proxy == ProxySettings(mode: .manual, url: "http://proxy.test:3128"))
        #expect(engine.settings.slowLimit == 250_000)
        #expect(engine.settings.runAfter == ["/bin/true", "{file}"])
        #expect(engine.settings.trackerLists.count == 2)
        var other = engine.settings
        other.proxy = ProxySettings()
        editor.follow(other)
        #expect(editor.proxy == ProxyFields(ProxySettings()))
    }
}
