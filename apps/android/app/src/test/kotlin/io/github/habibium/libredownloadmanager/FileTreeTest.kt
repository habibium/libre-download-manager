package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.TorrentFile
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class FileTreeTest {
    private fun tree(vararg paths: String) = FileTree(paths.mapIndexed { index, path -> TorrentFile(index.toUInt(), path, 10u, 5u, true) })

    private fun FileTree.names(open: Set<String>) = rows(open).map { "${"  ".repeat(it.depth)}${it.name}" }

    @Test
    fun foldersComeFirstAndNumbersCount() {
        val tree = tree("b/Part 10.mkv", "readme.txt", "b/Part 9.mkv", "a/x/deep.txt", "b/part 1.mkv")
        assertEquals(listOf("a", "b", "readme.txt"), tree.names(emptySet()))
        assertEquals(
            listOf("a", "  x", "    deep.txt", "b", "  part 1.mkv", "  Part 9.mkv", "  Part 10.mkv", "readme.txt"),
            tree.names(tree.folders.mapTo(HashSet()) { it.path }),
        )
    }

    @Test
    fun foldersSumUpAndKnowTheirChoice() {
        val tree = tree("a/1", "a/b/2", "c")
        val a = tree.roots[0]
        assertEquals(listOf(20L, 10L), listOf(a.size, a.downloaded))
        assertEquals(setOf(0u, 1u), a.indexes.toSet())
        assertEquals(Choice.All, a.choice(setOf(0u, 1u)))
        assertEquals(Choice.Some, a.choice(setOf(1u, 2u)))
        assertEquals(Choice.None, a.choice(setOf(2u)))
        assertEquals(20, tree.size(setOf(0u, 2u)))
    }

    @Test
    fun oddPathsDoNoHarm() {
        val tree = tree("", "a//b", "/a/c", "same", "same")
        val rows = tree.rows(setOf("a/"))
        assertEquals("every row needs its own key", rows.size, rows.map { it.path }.toSet().size)
        assertEquals(5, tree.roots.sumOf { it.indexes.size })
    }

    @Test
    fun thousandsOfFilesAreNoProblem() {
        val tree = FileTree(List(20_000) { TorrentFile(it.toUInt(), "folder ${it / 100}/sub/file $it", 1u, 0u, true) })
        assertEquals(200, tree.roots.size)
        assertTrue(tree.rows(emptySet()).size == 200)
        assertEquals("folder 9", tree.roots[9].name)
    }
}
