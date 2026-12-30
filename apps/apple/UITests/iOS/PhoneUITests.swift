import XCTest

@MainActor
final class PhoneUITests: XCTestCase {
    /// The system asks once, after the first download.
    private static var hasAnswered = false

    private var app: XCUIApplication!
    /// Set if a page takes the place of the list.
    private var isPhone = false

    override func setUp() async throws {
        continueAfterFailure = false
        isPhone = try setting("LDM_TEST_DEVICE") == "iPhone"
        app = XCUIApplication()
        // Torrents only ask the tracker of the test.
        app.launchEnvironment["LDM_TORRENT_NODES"] = ""
        app.launch()
    }

    private func add(_ path: String) throws {
        app.buttons["Add Download"].firstMatch.appears().tap()
        let links = app.descendants(matching: .any)["links"].firstMatch.appears()
        links.tap()
        links.typeText(try setting("LDM_TEST_SERVER") + path)
        app.navigationBars["Add Download"].buttons["Add"].tap()
        if !Self.hasAnswered {
            let allow = XCUIApplication(bundleIdentifier: "com.apple.springboard").buttons["Allow"]
            if allow.waitForExistence(timeout: 5) { allow.tap() }
            Self.hasAnswered = true
        }
        app.element(with: String(path.dropFirst())).appears()
    }

    private func goBack(from page: String) {
        if isPhone { app.navigationBars[page].buttons.firstMatch.appears().tap() }
    }

    /// 80 MB with 500 kB/s per connection, so most of it has to arrive while the app is away.
    func testGoesOnInTheBackground() throws {
        try XCTSkipUnless(isPhone, "nothing differs on the iPad, and it takes more than a minute")
        app.element(with: "No Downloads").appears()
        keepScreenshot("ios-light-empty", of: app)
        try add("/background.bin")
        app.element(with: "/s").appears()
        XCUIDevice.shared.press(.home)
        Thread.sleep(forTimeInterval: 40)
        app.activate()
        let finished = app.descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS 'background.bin' AND label ENDSWITH '80.0\u{a0}MB'"))
            .firstMatch
        XCTAssertTrue(finished.waitForExistence(timeout: 90))
    }

    /// After the other one, because its limit stays.
    func testLooksAndSettings() throws {
        if !isPhone { keepScreenshot("ios-light-empty", of: app) }
        app.buttons["Settings"].firstMatch.appears().tap()
        keepScreenshot("ios-light-settings", of: app)
        app.buttons["Downloads"].firstMatch.appears().tap()
        app.element(with: "Simultaneous downloads").appears()
        app.navigationBars["Downloads"].buttons.firstMatch.tap()
        app.buttons["General"].firstMatch.appears().tap()
        app.element(with: "Sort into folders").appears()
        keepScreenshot("ios-light-settings-general", of: app)
        app.navigationBars["General"].buttons.firstMatch.tap()
        app.buttons["Speed and Times"].firstMatch.appears().tap()
        // 1 MB/s for all, so that there is something to look at. A tap in the middle would only hit the text.
        app.switches["Limit download speed"].firstMatch.appears()
            .coordinate(withNormalizedOffset: CGVector(dx: 0.93, dy: 0.5)).tap()
        keepScreenshot("ios-light-settings-speed", of: app)
        app.navigationBars["Speed and Times"].buttons.firstMatch.tap()
        app.buttons["Done"].firstMatch.appears().tap()

        try add("/no-range.bin")
        app.element(with: "Continues only while this app is open").appears()
        // Takes 100 seconds. A busy machine needs up to 30 to look at the screen once.
        try add("/changing.bin")
        if isPhone { app.element(with: "changing.bin").tap() }
        // What is further down does not exist before it is on screen.
        app.element(with: "Parts").appears()
        Thread.sleep(forTimeInterval: 5)
        keepScreenshot("ios-light-details", of: app)
        app.buttons["Pause"].firstMatch.appears().tap()
        app.element(with: "Paused").appears()
        // On the right, where the iPad has the details.
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.8))
            .press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.3)))
        app.element(with: "Original server").appears()
        keepScreenshot("ios-light-sources", of: app)
        goBack(from: "Details")
        app.buttons["Resume"].firstMatch.appears().tap()
        app.element(with: "/s").appears()

        // The simulator ignores `XCUIDevice.appearance`.
        app.terminate()
        app.launchArguments = ["-LDMAppearance", "dark"]
        app.launch()
        // There is another one in the details, which the iPad shows as well.
        app.navigationBars.buttons["More"].firstMatch.appears().tap()
        app.buttons["Statistics"].firstMatch.appears().tap()
        app.element(with: "Downloaded Each Day").appears()
        Thread.sleep(forTimeInterval: 5)
        keepScreenshot("ios-dark-statistics", of: app)
        goBack(from: "Statistics")
        app.element(with: "changing.bin").appears()
        keepScreenshot("ios-dark-list", of: app)

        app.open(try XCTUnwrap(URL(string: try setting("LDM_TEST_MAGNET"))))
        app.element(with: "readme.txt").appears()
        keepScreenshot("ios-dark-torrent", of: app)
        app.navigationBars["Add Download"].buttons["Cancel"].tap()
        app.element(with: "changing.bin").appears()
    }
}
