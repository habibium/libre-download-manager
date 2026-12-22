import XCTest

/// Drives the app against an engine with its own state and download folder.
@MainActor
final class MacUITests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() async throws {
        continueAfterFailure = false
    }

    private func launch(dark: Bool = false) throws {
        app = XCUIApplication()
        app.launchEnvironment["LDM_STATE_DIR"] = try setting("LDM_TEST_STATE")
        app.launchArguments = ["-ApplePersistenceIgnoreState", "YES"] + (dark ? ["-AppleInterfaceStyle", "Dark"] : [])
        app.launch()
    }

    private func add(_ path: String) throws {
        app.typeKey("n", modifierFlags: .command)
        let links = app.descendants(matching: .any)["links"].firstMatch.appears()
        links.click()
        links.typeKey("a", modifierFlags: .command)
        links.typeText(try setting("LDM_TEST_SERVER") + path)
        app.sheets.buttons["Add"].click()
        app.element(with: String(path.dropFirst())).appears()
    }

    func testDownloadsFromStartToFinish() throws {
        try launch()
        app.element(with: "No Downloads").appears()
        keepScreenshot("mac-light-empty", of: app.windows.firstMatch)

        try add("/slow.bin")
        app.buttons["Pause"].firstMatch.appears().click()
        app.buttons["Resume"].firstMatch.appears()
        app.element(with: "Paused").appears()

        try add("/small.bin")
        app.buttons["Show in Finder"].firstMatch.appears()
        try add("/error-404.bin")
        app.buttons["Retry"].firstMatch.appears()
        app.buttons["Resume"].firstMatch.click()
        app.buttons["Pause"].firstMatch.appears()
        app.element(with: "/s").appears()
        keepScreenshot("mac-light-list", of: app.windows.firstMatch)

        // Closing the app does not stop the download.
        app.typeKey("q", modifierFlags: .command)
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 10))
        try launch(dark: true)
        app.element(with: "slow.bin").appears()
        app.buttons["Pause"].firstMatch.appears()
        keepScreenshot("mac-dark-list", of: app.windows.firstMatch)

        app.typeKey("n", modifierFlags: .command)
        app.descendants(matching: .any)["links"].firstMatch.appears()
        keepScreenshot("mac-dark-add", of: app.windows.firstMatch)
        app.sheets.buttons["Cancel"].click()

        app.typeKey(",", modifierFlags: .command)
        app.element(with: "Simultaneous downloads").appears()
        keepScreenshot("mac-dark-settings", of: app.windows.element(boundBy: 0))
        app.buttons["Browsers"].firstMatch.click()
        app.element(with: "Take over downloads").appears()
        keepScreenshot("mac-dark-browsers", of: app.windows.element(boundBy: 0))
    }

    /// Last in the alphabet, because it stops the engine for good.
    func testStoppingTheEngine() throws {
        try launch()
        app.element(with: "small.bin").appears()
        app.menuBars.menuBarItems.element(boundBy: 1).click()
        app.menuItems["Quit and Stop Downloads"].appears().click()
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 20))
    }
}
