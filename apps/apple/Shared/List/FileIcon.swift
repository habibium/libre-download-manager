import LdmKit
import SwiftUI
import UniformTypeIdentifiers

/// What kind of file it is. Reads nothing that changes with the progress.
struct FileIcon: View {
    let item: DownloadItem
    @ScaledMetric private var size: Double

    init(item: DownloadItem, size: Double) {
        self.item = item
        _size = ScaledMetric(wrappedValue: size, relativeTo: .body)
    }

    private var isFolder: Bool { FileSymbol.isFolder(item.filename, item.kind) }

    var body: some View {
        image.accessibilityHidden(true)
    }

    #if os(macOS)
        /// The icon the Finder will show.
        private var image: some View {
            let ending = (item.filename as NSString).pathExtension
            let known = item.base.isPage ? .html : UTType(filenameExtension: ending)
            // Videos get their ending only when the page has been read.
            let type = isFolder ? .folder : known ?? (item.kind == .media ? .movie : .data)
            return Image(nsImage: NSWorkspace.shared.icon(for: type))
                .resizable()
                .frame(width: size, height: size)
        }
    #else
        private var image: some View {
            Image(systemName: item.base.isPage ? "globe" : FileSymbol.name(for: item.filename, isFolder: isFolder))
                .font(.system(size: size * 0.5))
                .foregroundStyle(.secondary)
                .frame(width: size, height: size)
                .background(.quaternary.opacity(0.6), in: .rect(cornerRadius: size / 4))
        }
    #endif
}
