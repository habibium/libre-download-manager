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
    /// Whatever kind of element holds this text, as its label or its value.
    func element(with text: String) -> XCUIElement {
        descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", text, text)).firstMatch
    }

    @discardableResult
    func appears(within seconds: TimeInterval = 20, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
        XCTAssertTrue(waitForExistence(timeout: seconds), "\(self) did not appear", file: file, line: line)
        return self
    }
}
