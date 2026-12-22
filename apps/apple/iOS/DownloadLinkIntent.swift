import AppIntents

/// Lets shortcuts start downloads.
struct DownloadLinkIntent: AppIntent {
    static let title: LocalizedStringResource = "Download Link"
    static let description = IntentDescription("Downloads a file from a web link.")
    static let openAppWhenRun = true

    @Parameter(title: "Link") var link: URL
    @Dependency private var phone: PhoneModel

    @MainActor
    func perform() async throws -> some IntentResult {
        await phone.add([link.absoluteString])
        return .result()
    }
}
