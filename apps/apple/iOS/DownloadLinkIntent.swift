import AppIntents
import LdmKit

/// Lets shortcuts start downloads.
struct DownloadLinkIntent: AppIntent {
    static let title: LocalizedStringResource = "Download Link"
    static let description = IntentDescription("Downloads what a web or magnet link leads to.")
    static let openAppWhenRun = true

    @Parameter(title: "Link") var link: URL
    @Dependency private var phone: PhoneModel

    @MainActor
    func perform() async throws -> some IntentResult {
        await phone.add(Offer(links: [link.absoluteString]))
        return .result()
    }
}
