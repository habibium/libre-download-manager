import XCTest

@MainActor
final class PhoneUITests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() async throws {
        continueAfterFailure = false
        XCUIDevice.shared.appearance = .light
        app = XCUIApplication()
        app.launch()
    }

    private func add(_ path: String) throws {
        app.buttons["Add Download"].firstMatch.appears().tap()
        let links = app.descendants(matching: .any)["links"].firstMatch.appears()
        links.tap()
        links.typeText(try setting("LDM_TEST_SERVER") + path)
        app.navigationBars["Add Download"].buttons["Add"].tap()
        allowNotifications()
        app.element(with: String(path.dropFirst())).appears()
    }

    /// The system asks once, after the first download.
    private func allowNotifications() {
        let allow = XCUIApplication(bundleIdentifier: "com.apple.springboard").buttons["Allow"]
        if allow.waitForExistence(timeout: 3) { allow.tap() }
    }

    func testDownloadsFromStartToFinish() throws {
        app.element(with: "No Downloads").appears()
        keepScreenshot("ios-light-empty", of: app)

        try add("/slow.bin")
        app.buttons["Pause"].firstMatch.appears().tap()
        app.buttons["Resume"].firstMatch.appears()
        app.element(with: "Paused").appears()
        try add("/small.bin")
        app.buttons["Share"].firstMatch.appears()
        try add("/no-range.bin")
        app.element(with: "Continues only while this app is open").appears()
        app.buttons["Resume"].firstMatch.tap()
        app.element(with: "/s").appears()
        keepScreenshot("ios-light-list", of: app)
        XCUIDevice.shared.appearance = .dark
        keepScreenshot("ios-dark-list", of: app)

        app.buttons["More"].firstMatch.tap()
        app.buttons["Settings"].firstMatch.appears().tap()
        app.element(with: "Simultaneous downloads").appears()
        keepScreenshot("ios-dark-settings", of: app)
        app.buttons["Done"].tap()

        // The app is ended and started again.
        app.terminate()
        app.launch()
        app.element(with: "slow.bin").appears()
        app.element(with: "small.bin").appears()
    }

    /// 100 MB with 2 MB/s per connection, so most of it has to arrive while the app is away.
    func testGoesOnInTheBackground() throws {
        try add("/changing.bin")
        app.element(with: "/s").appears()
        XCUIDevice.shared.press(.home)
        Thread.sleep(forTimeInterval: 40)
        app.activate()
        let finished = app.descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS 'changing.bin' AND label ENDSWITH '100.0 MB'")).firstMatch
        XCTAssertTrue(finished.waitForExistence(timeout: 90))
        keepScreenshot("ios-light-finished", of: app)
    }
}
