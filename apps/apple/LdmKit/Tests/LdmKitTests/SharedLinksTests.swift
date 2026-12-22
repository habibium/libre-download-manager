import Foundation
import Testing

@testable import LdmKit

struct SharedLinksTests {
    @Test func sharedLinksArriveOnceAndInOrder() throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: folder) }
        let links = SharedLinks(folder: folder)
        #expect(links.take().isEmpty)
        try links.add(["https://a.test/2", "https://a.test/1"])
        try links.add(["https://a.test/3", "https://a.test/1"])
        #expect(links.take() == ["https://a.test/2", "https://a.test/1", "https://a.test/3"])
        #expect(links.take().isEmpty)
    }
}
