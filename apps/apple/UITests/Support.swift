import XCTest

extension XCTestCase {
    /// Set by scripts/test.sh.
    func setting(_ name: String) throws -> String {
        try XCTUnwrap(ProcessInfo.processInfo.environment[name], "run scripts/test.sh")
    }

    @MainActor
    func keepScreenshot(_ name: String, of object: any XCUIScreenshotProviding) {
        let attachment = XCTAttachment(screenshot: object.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}

@MainActor
extension XCUIElement {
    /// Whatever kind of element holds this text as its label, or a text as its value: the values of others
    /// can be numbers, in which nobody can look for a text.
    func element(with text: String) -> XCUIElement {
        let predicate = NSPredicate(
            format: "label CONTAINS %@ OR (elementType == %lu AND value CONTAINS %@)", text,
            XCUIElement.ElementType.staticText.rawValue, text)
        #if os(macOS)
            // Without the menu bar, whose many entries make the search slow.
            return windows.descendants(matching: .any).matching(predicate).firstMatch
        #else
            return descendants(matching: .any).matching(predicate).firstMatch
        #endif
    }

    @discardableResult
    func appears(within seconds: TimeInterval = 20, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
        XCTAssertTrue(waitForExistence(timeout: seconds), "\(self) did not appear", file: file, line: line)
        return self
    }
}
