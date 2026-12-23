import CoreTransferable
import Foundation
import LdmKit
import UniformTypeIdentifiers

/// Something dropped, pasted or shared: text that may hold links, or a torrent file.
enum OfferedItem: Transferable {
    case text(String)
    case url(URL)
    case torrent(TorrentData)

    static var transferRepresentation: some TransferRepresentation {
        // Other apps on the phone give the content instead of a place.
        FileRepresentation(importedContentType: UTType(filenameExtension: "torrent") ?? .data) { received in
            OfferedItem.torrent(try TorrentData(contentsOf: received.file))
        }
        ProxyRepresentation(importing: { (url: URL) in OfferedItem.url(url) })
        ProxyRepresentation(importing: { (text: String) in OfferedItem.text(text) })
    }
}

extension Offer {
    /// Throws what is wrong with a file.
    init(_ items: [OfferedItem]) throws(EngineError) {
        self.init()
        for item in items {
            switch item {
            case .text(let text): append(Offer(links: Links.find(in: text)))
            case .url(let url): append(try Offer(urls: [url]))
            case .torrent(let torrent): append(Offer(torrents: [torrent]))
            }
        }
    }
}

extension DownloadsModel {
    /// Returns whether there was anything to add. Otherwise the user hears why not.
    @discardableResult
    func open(_ items: [OfferedItem], otherwise complaint: String) -> Bool {
        do throws(EngineError) {
            let offer = try Offer(items)
            if offer.isEmpty { notice = complaint } else { open(offer) }
            return !offer.isEmpty
        } catch {
            notice = error.message
            return false
        }
    }
}
