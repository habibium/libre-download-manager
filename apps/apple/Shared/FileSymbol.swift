import LdmKit
import UniformTypeIdentifiers

enum FileSymbol {
    /// Picks a symbol by the ending of the name.
    static func name(for filename: String, isFolder: Bool = false) -> String {
        if isFolder { return "folder" }
        guard let type = UTType(filenameExtension: (filename as NSString).pathExtension) else { return "doc" }
        let symbols: [(UTType, String)] = [
            (.image, "photo"), (.movie, "film"), (.audio, "music.note"), (.diskImage, "opticaldisc"),
            (.archive, "doc.zipper"), (.pdf, "doc.richtext"), (.application, "app"), (.text, "doc.text"),
        ]
        return symbols.first { type.conforms(to: $0.0) }?.1 ?? "doc"
    }

    /// A torrent often is a folder, whose name says nothing about a type.
    static func isFolder(_ filename: String, _ kind: DownloadKind) -> Bool {
        kind == .torrent && UTType(filenameExtension: (filename as NSString).pathExtension)?.isDeclared != true
    }
}

extension UTType {
    static let torrent = UTType(filenameExtension: "torrent") ?? .data
}
