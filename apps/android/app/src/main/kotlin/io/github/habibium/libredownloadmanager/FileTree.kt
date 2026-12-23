package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.TorrentFile

enum class Choice { All, Some, None }

/** A folder or file of a torrent. */
class FileNode(
    /** Unique within the tree. */
    val path: String,
    val name: String,
    val depth: Int,
    /** Null for folders. */
    val file: TorrentFile?,
    val children: List<FileNode>,
) {
    val isFolder get() = file == null

    /** Of all files below. */
    val indexes: List<UInt> = file?.let { listOf(it.index) } ?: children.flatMap { it.indexes }
    val size: Long = file?.size?.asLong() ?: children.sumOf { it.size }
    val downloaded: Long = file?.downloaded?.asLong() ?: children.sumOf { it.downloaded }

    fun choice(chosen: Set<UInt>): Choice = when (indexes.count { it in chosen }) {
        0 -> Choice.None
        indexes.size -> Choice.All
        else -> Choice.Some
    }
}

/** The files of a torrent by folder: folders first, then by name, with numbers in their natural order. */
class FileTree(files: List<TorrentFile>) {
    val roots: List<FileNode> = build(files.map { it.path.split('/').filter(String::isNotEmpty) to it }, "", 0)
    val files: List<TorrentFile> = files
    val folders: List<FileNode> = roots.flatMap(::foldersIn)

    /** What is visible while only the folders in [open] show their content. */
    fun rows(open: Set<String>): List<FileNode> = buildList { roots.forEach { addRows(it, open) } }

    fun size(chosen: Set<UInt>): Long = files.sumOf { if (it.index in chosen) it.size.asLong() else 0 }

    private fun MutableList<FileNode>.addRows(node: FileNode, open: Set<String>) {
        add(node)
        if (node.isFolder && node.path in open) node.children.forEach { addRows(it, open) }
    }

    private fun foldersIn(node: FileNode): List<FileNode> =
        if (node.isFolder) listOf(node) + node.children.flatMap(::foldersIn) else emptyList()

    private fun build(entries: List<Pair<List<String>, TorrentFile>>, parent: String, depth: Int): List<FileNode> {
        val (files, nested) = entries.partition { (parts, _) -> parts.size <= depth + 1 }
        val folders = nested.groupBy { (parts, _) -> parts[depth] }.map { (name, below) ->
            val path = "$parent$name/"
            FileNode(path, name, depth, null, build(below, path, depth + 1))
        }
        val leaves = files.map { (parts, file) ->
            // The index keeps files of the same name apart.
            val name = parts.lastOrNull() ?: file.path
            FileNode("$parent$name#${file.index}", name, depth, file, emptyList())
        }
        return folders.sortedWith(compareBy(naturalOrder) { it.name }) + leaves.sortedWith(compareBy(naturalOrder) { it.name })
    }

    companion object {
        /** "Part 9" before "Part 10". */
        val naturalOrder: Comparator<String> = Comparator { a, b ->
            val left = chunks(a)
            val right = chunks(b)
            for (index in 0 until minOf(left.size, right.size)) {
                val (x, y) = left[index] to right[index]
                val order = if (x[0].isDigit() && y[0].isDigit()) {
                    val (p, q) = x.trimStart('0') to y.trimStart('0')
                    if (p.length != q.length) p.length.compareTo(q.length) else p.compareTo(q)
                } else {
                    x.compareTo(y, ignoreCase = true)
                }
                if (order != 0) return@Comparator order
            }
            if (left.size != right.size) left.size.compareTo(right.size) else a.compareTo(b)
        }

        private fun chunks(text: String): List<String> = buildList {
            var start = 0
            for (index in 1..text.length) {
                if (index == text.length || text[index].isDigit() != text[start].isDigit()) {
                    if (start < index) add(text.substring(start, index))
                    start = index
                }
            }
        }
    }
}
