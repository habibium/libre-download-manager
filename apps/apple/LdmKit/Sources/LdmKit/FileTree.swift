import Foundation

/// The files of a torrent as folders, with sums and check marks for whole folders.
public struct FileTree: Sendable, Equatable {
    public enum Choice: Sendable {
        case nothing
        case some
        case everything
    }

    public struct Node: Sendable, Equatable {
        public let name: String
        fileprivate let parent: Int?
        /// Index in the torrent; `nil` for folders.
        fileprivate var file: Int?
        fileprivate var isSelected = true
        fileprivate(set) var children: [Int] = []
        /// Sums for folders.
        public fileprivate(set) var size: UInt64 = 0
        fileprivate var selectedSize: UInt64 = 0
        fileprivate var downloaded: UInt64 = 0
        fileprivate var files = 0
        fileprivate var selectedFiles = 0

        public var isFolder: Bool { file == nil }

        public var choice: Choice {
            selectedFiles == 0 ? .nothing : selectedFiles == files ? .everything : .some
        }

        /// Of what was chosen, or of the file itself.
        public var fraction: Double {
            let size = selectedSize > 0 ? selectedSize : size
            return size == 0 ? 1 : min(Double(downloaded) / Double(size), 1)
        }
    }

    /// One line of the list.
    public struct Row: Identifiable, Sendable, Equatable {
        public let id: Int
        public let depth: Int
        public let isOpen: Bool
        public let node: Node
    }

    /// Folders come before what is in them, so sums can be made in one pass from the end.
    private var nodes: [Node] = []
    private var roots: [Int] = []
    private var byFile: [Int: Int] = [:]
    private var open: Set<Int> = []

    public init(_ files: [TorrentFile]) {
        var folders: [String: Int] = [:]
        for file in files {
            var parent: Int?
            var path = ""
            let parts = file.path.split(separator: "/")
            for (depth, part) in parts.enumerated() {
                path += "/" + part
                if depth == parts.count - 1 {
                    let node = add(String(part), to: parent)
                    nodes[node].file = file.index
                    nodes[node].files = 1
                    nodes[node].isSelected = file.selected
                    byFile[file.index] = node
                } else if let folder = folders[path] {
                    parent = folder
                } else {
                    let folder = add(String(part), to: parent)
                    folders[path] = folder
                    parent = folder
                }
            }
        }
        sort()
        update(files)
        // A folder that everything is in has nothing to choose.
        if roots.count == 1 { open = Set(roots) }
    }

    private mutating func add(_ name: String, to parent: Int?) -> Int {
        nodes.append(Node(name: name, parent: parent))
        let index = nodes.count - 1
        if let parent { nodes[parent].children.append(index) } else { roots.append(index) }
        return index
    }

    /// Folders first, then as in the Finder: "Part 2" before "Part 10".
    private mutating func sort() {
        let nodes = nodes
        func isBefore(_ a: Int, _ b: Int) -> Bool {
            if nodes[a].isFolder != nodes[b].isFolder { return nodes[a].isFolder }
            return nodes[a].name.localizedStandardCompare(nodes[b].name) == .orderedAscending
        }
        roots.sort(by: isBefore)
        for index in nodes.indices { self.nodes[index].children.sort(by: isBefore) }
    }

    /// Takes over new progress. Returns false if these are not the same files. Check marks stay as
    /// they are, because the user may be ahead of the engine.
    @discardableResult
    public mutating func update(_ files: [TorrentFile]) -> Bool {
        guard files.count == byFile.count else { return false }
        for file in files {
            guard let node = byFile[file.index] else { return false }
            nodes[node].size = file.size
            nodes[node].downloaded = file.downloaded
        }
        sum()
        return true
    }

    private mutating func sum() {
        for index in nodes.indices where nodes[index].isFolder {
            nodes[index].size = 0
            nodes[index].selectedSize = 0
            nodes[index].downloaded = 0
            nodes[index].files = 0
            nodes[index].selectedFiles = 0
        }
        for index in nodes.indices.reversed() {
            if !nodes[index].isFolder {
                nodes[index].selectedFiles = nodes[index].isSelected ? 1 : 0
                nodes[index].selectedSize = nodes[index].isSelected ? nodes[index].size : 0
            }
            let node = nodes[index]
            guard let parent = node.parent else { continue }
            nodes[parent].size += node.size
            nodes[parent].selectedSize += node.selectedSize
            nodes[parent].downloaded += node.isFolder || node.isSelected ? node.downloaded : 0
            nodes[parent].files += node.files
            nodes[parent].selectedFiles += node.selectedFiles
        }
    }

    public mutating func choose(_ node: Int, _ isSelected: Bool) {
        var left = [node]
        while let node = left.popLast() {
            nodes[node].isSelected = isSelected
            left += nodes[node].children
        }
        sum()
    }

    public mutating func toggle(_ node: Int) {
        choose(node, nodes[node].choice != .everything)
    }

    public mutating func toggleOpen(_ folder: Int) {
        if open.remove(folder) == nil { open.insert(folder) }
    }

    /// What is visible with the folders that are open.
    public var rows: [Row] {
        var rows: [Row] = []
        func add(_ indexes: [Int], depth: Int) {
            for index in indexes {
                let isOpen = open.contains(index)
                rows.append(Row(id: index, depth: depth, isOpen: isOpen, node: nodes[index]))
                if isOpen { add(nodes[index].children, depth: depth + 1) }
            }
        }
        add(roots, depth: 0)
        return rows
    }

    public var isEmpty: Bool { byFile.isEmpty }
    public var count: Int { byFile.count }

    /// Indexes in the torrent, in order.
    public var chosen: [Int] {
        nodes.filter { $0.isSelected }.compactMap(\.file).sorted()
    }

    public var chosenSize: UInt64 { roots.reduce(0) { $0 + nodes[$1].selectedSize } }

    /// "3 of 7 files, 701.2 MB"
    public var summary: String {
        let (chosen, size) = (chosen.count, Format.size(chosenSize))
        if count == 1 { return size }
        return chosen == count ? "\(count) files, \(size)" : "\(chosen) of \(count) files, \(size)"
    }
}
