import XCTest

/// Drives the app against an engine with its own state and download folder. Everything together is
/// limited to 1 MB/s, so that there is something to look at.
@MainActor
final class MacUITests: XCTestCase {
    private var app: XCUIApplication!
    private var window: XCUIElement { app.windows.firstMatch }

    override func setUp() async throws {
        continueAfterFailure = false
    }

    private func launch(dark: Bool = false, state: String = "LDM_TEST_STATE") throws {
        app = XCUIApplication()
        app.launchEnvironment["LDM_STATE_DIR"] = try setting(state)
        // Torrents only ask the tracker of the test.
        app.launchEnvironment["LDM_TORRENT_NODES"] = ""
        app.launchArguments = [
            "-ApplePersistenceIgnoreState", "YES", "-Panel", "details", "-LDMAppearance", dark ? "dark" : "light",
            "-LDMSecondsToUndo", "60", "-LDMAnyEngine", state == "LDM_TEST_DEMO" ? "YES" : "NO",
        ]
        app.launch()
    }

    private func openAddDialog(with text: String) {
        app.typeKey("n", modifierFlags: .command)
        let links = app.descendants(matching: .any)["links"].firstMatch.appears()
        links.click()
        links.typeKey("a", modifierFlags: .command)
        links.typeText(text)
    }

    private func add(_ path: String) throws {
        openAddDialog(with: try setting("LDM_TEST_SERVER") + path)
        app.sheets.buttons["Add"].click()
        app.element(with: String(path.dropFirst())).appears()
    }

    func testDownloadsFromStartToFinish() throws {
        try launch()
        app.element(with: "No Downloads").appears()
        keepScreenshot("mac-light-empty", of: window)

        try add("/small.bin")
        app.buttons["Show in Finder"].firstMatch.appears()
        try add("/error-404.bin")
        app.element(with: "The file has moved").appears()
        app.buttons["Open in Browser"].firstMatch.appears()
        keepScreenshot("mac-light-error", of: window)

        try add("/mirrored.bin")
        app.element(with: "Parts").appears()
        app.typeKey(.upArrow, modifierFlags: [.command, .option])
        app.element(with: "High priority").appears()
        // A few seconds make a line of the points in the graph.
        Thread.sleep(forTimeInterval: 6)
        keepScreenshot("mac-light-details", of: window)
        app.typeKey(".", modifierFlags: .command)
        app.element(with: "Paused").appears()

        app.element(with: "small.bin").click()
        app.typeKey(.delete, modifierFlags: [])
        app.buttons["Undo"].firstMatch.appears().click()
        app.element(with: "small.bin").appears()
        app.typeKey("/", modifierFlags: [.command, .option])
        app.buttons["Pause"].firstMatch.appears()

        // Closing the app does not stop the download.
        app.typeKey("q", modifierFlags: .command)
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 10))
        try launch(dark: true)
        app.element(with: "mirrored.bin").appears()
        app.buttons["Pause"].firstMatch.appears()
        app.typeKey("i", modifierFlags: [.command, .shift])
        app.element(with: "Downloaded Each Day").appears()
        keepScreenshot("mac-dark-statistics", of: window)
    }

    /// Pictures with full charts, from an engine that pretends.
    func testMadeUpDownloads() throws {
        for dark in [false, true] {
            try launch(dark: dark, state: "LDM_TEST_DEMO")
            let look = dark ? "dark" : "light"
            // With the comma, because the name of another one goes on.
            for (name, part) in [("blender", "Parts"), ("Big Buck Bunny,", "Peers")] {
                app.element(with: name).appears().click()
                app.element(with: part).appears()
                keepScreenshot("mac-\(look)-demo-\(name.prefix(3).lowercased())", of: window)
            }
            app.typeKey("i", modifierFlags: [.command, .shift])
            app.element(with: "Downloaded Each Day").appears()
            keepScreenshot("mac-\(look)-demo-statistics", of: window)
            app.typeKey("q", modifierFlags: .command)
            XCTAssertTrue(app.wait(for: .notRunning, timeout: 10))
        }
    }

    /// Everything that needs an engine which pretends: videos, a page of links, and the end of the countdown.
    func testVideosPagesAndPlans() throws {
        try launch(state: "LDM_TEST_DEMO")
        openAddDialog(with: "https://youtu.be/one")
        app.element(with: "Blender · YouTube").appears()
        app.element(with: "Plays everywhere").appears()
        keepScreenshot("mac-light-video", of: window)
        app.sheets.buttons["Cancel"].click()

        openAddDialog(with: "https://files.example.org/[001-120].jpg")
        app.element(with: "120").appears()
        app.sheets.buttons["Cancel"].click()

        app.typeKey("l", modifierFlags: .command)
        let page = app.descendants(matching: .any)["page"].firstMatch.appears()
        page.typeText("example.org/course\r")
        app.element(with: "handbook.pdf").appears()
        app.buttons["Select all"].firstMatch.click()
        keepScreenshot("mac-light-page", of: window)
        app.sheets.buttons["Cancel"].click()

        app.menuBars.menuBarItems["Downloads"].click()
        app.menuItems["When Everything Is Done"].appears().hover()
        // The Apple menu has one as well.
        app.menuBars.menuBarItems["Downloads"].menuItems["Shut Down"].appears().click()
        app.element(with: "Shuts down in").appears()
        keepScreenshot("mac-light-countdown", of: window)
        app.buttons["Cancel"].firstMatch.click()
        XCTAssertTrue(app.element(with: "Shuts down in").waitForNonExistence(timeout: 10))
    }

    func testTorrentsAndSettings() throws {
        try launch(dark: true)
        app.element(with: "mirrored.bin").appears()
        openAddDialog(with: try setting("LDM_TEST_MAGNET"))
        app.element(with: "readme.txt").appears()
        keepScreenshot("mac-dark-torrent", of: window)
        app.sheets.buttons["Add"].click()
        app.element(with: "Conference 2026").appears()
        app.element(with: "Parts").appears()
        keepScreenshot("mac-dark-torrent-details", of: window)

        app.typeKey(",", modifierFlags: .command)
        app.buttons["Downloads"].firstMatch.appears().click()
        app.element(with: "Simultaneous downloads").appears()
        for (tab, text) in [
            ("General", "Sort into folders"), ("Speed and Times", "Slow mode"), ("Videos", "Programs for videos"),
            ("Network", "Use mirrors"), ("Torrents", "Send back"), ("Browsers", "Take over downloads"),
        ] {
            app.buttons[tab].firstMatch.click()
            app.element(with: text).appears()
            keepScreenshot("mac-dark-settings-\(tab.lowercased())", of: app.windows.element(boundBy: 0))
        }
    }

    /// Last in the alphabet, because it stops the engine for good.
    func testZeroProgramsRemain() throws {
        try launch()
        app.element(with: "small.bin").appears()
        app.menuBars.menuBarItems.element(boundBy: 1).click()
        app.menuItems["Quit and Stop Downloads"].appears().click()
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 20))
    }
}
