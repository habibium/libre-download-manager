import CoreTransferable
import Foundation

/// Something dropped or pasted that may hold web links: a link by itself or any text.
struct LinkText: Transferable {
    let text: String

    static var transferRepresentation: some TransferRepresentation {
        ProxyRepresentation(importing: { (url: URL) in LinkText(text: url.absoluteString) })
        ProxyRepresentation(importing: { (text: String) in LinkText(text: text) })
    }
}

extension [LinkText] {
    var joined: String { map(\.text).joined(separator: "\n") }
}
