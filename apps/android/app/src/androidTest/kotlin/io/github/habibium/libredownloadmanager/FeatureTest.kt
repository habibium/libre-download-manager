package io.github.habibium.libredownloadmanager

import android.content.ClipData
import android.content.ClipboardManager
import android.net.ConnectivityManager
import androidx.compose.ui.test.ComposeTimeoutException
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.SettingsChange
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.Base64
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Plans, categories, pages, new links, logins and archives, with the real engine. */
@RunWith(AndroidJUnit4::class)
class FeatureTest {
    @get:Rule
    val compose = createEmptyComposeRule()
    private val server = LittleServer()
    private val folder = File(Folders.downloads, "LDM test")

    @Before
    fun startEmpty() = runBlocking<Unit> {
        app.preferences.askedForNotifications = true
        clearDownloads()
        folder.deleteRecursively()
    }

    @After
    fun tidyUp() = runBlocking {
        val engine = app.downloads.engine()
        engine.updateSettings(SettingsChange(sortIntoFolders = false, slowNow = false, unpack = false))
        engine.logins().forEach { engine.removeLogin(it.host) }
        clearDownloads()
        folder.deleteRecursively()
        server.close()
    }

    private fun await(text: String) = compose.waitUntil(20_000) {
        compose.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
    }

    private fun awaitGone(text: String) = compose.waitUntil(20_000) {
        compose.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes(atLeastOneRootRequired = false).isEmpty()
    }

    /** Unlike [awaitDownload], this lets the screens go on meanwhile. */
    private fun awaitHere(id: ULong, what: String, condition: (Download) -> Boolean): Download {
        val engine = runBlocking { app.downloads.engine() }
        try {
            compose.waitUntil(20_000) { condition(engine.get(id)) }
        } catch (timeout: ComposeTimeoutException) {
            throw AssertionError("$what never happened: ${engine.get(id).summary}", timeout)
        }
        return engine.get(id)
    }

    private fun awaitHere(id: ULong, state: DownloadState) = awaitHere(id, "$state") { it.state == state }

    private fun menuOf(name: String, entry: String) {
        compose.onNodeWithContentDescription("More actions for $name").performClick()
        compose.onNodeWithText(entry).performScrollTo().performClick()
    }

    private fun field(label: String) = compose.onNode(hasSetTextAction() and hasText(label))

    private fun mainMenu(entry: String) {
        compose.onNodeWithContentDescription("More options").performClick()
        compose.onNodeWithText(entry).performClick()
    }

    private fun zip(vararg files: Pair<String, String>): ByteArray {
        val content = ByteArrayOutputStream()
        ZipOutputStream(content).use { zip ->
            for ((name, text) in files) {
                zip.putNextEntry(ZipEntry(name))
                zip.write(text.toByteArray())
            }
        }
        return content.toByteArray()
    }

    @Test
    fun aPlannedDownloadStartsByItself() = runBlocking<Unit> {
        ActivityScenario.launch(MainActivity::class.java).use {
            val start = (System.currentTimeMillis() / 1000).toULong() + 8u
            val id = app.downloads.add(AddRequest("$SERVER/small.bin", startAt = start))
            await("Starts at")
            assertFalse("nothing to do until then", app.downloads.busy.value)
            assertEquals(start.toLong(), app.preferences.nextStart)
            awaitHere(id, DownloadState.COMPLETED)
            compose.waitUntil(5_000) { app.preferences.nextStart == 0L }
        }
    }

    @Test
    fun aRemovedPlanComesBackAsItWas() = runBlocking<Unit> {
        ActivityScenario.launch(MainActivity::class.java).use {
            val start = (System.currentTimeMillis() / 1000).toULong() + 3600u
            val id = app.downloads.add(AddRequest("$SERVER/small.bin", startAt = start))
            await("Starts ")
            menuOf("small.bin", "Remove from list")
            awaitHere(id, DownloadState.PAUSED)
            compose.onNodeWithText("Undo").performClick()
            awaitHere(id, "the same plan") { it.state == DownloadState.QUEUED && it.startAt == start }
        }
    }

    @Test
    fun aPlanCanBeMadeAndDropped() = runBlocking<Unit> {
        ActivityScenario.launch(MainActivity::class.java).use {
            val id = app.downloads.add(AddRequest("$SERVER/slow.bin", filename = "later.bin", speedLimit = 200_000u))
            awaitHere(id, "progress") { it.downloaded > 0uL }
            await("later.bin")
            menuOf("later.bin", "Start later…")
            compose.onNodeWithText("Start then").performClick()
            val planned = awaitHere(id, "a plan") { it.startAt != null }
            assertEquals(DownloadState.QUEUED, planned.state)
            await("Starts ")
            menuOf("later.bin", "Start now")
            assertNull(awaitHere(id, "going on") { it.state == DownloadState.DOWNLOADING }.startAt)
        }
    }

    @Test
    fun anArchiveIsUnpacked() = runBlocking<Unit> {
        val good = zip("notes/read me.txt" to "hello")
        val bad = zip("notes/read me.txt" to "hello", "../up.txt" to "no")
        server.answer = { path, _ -> LittleServer.Answer(if ("bad" in path) bad else good, "application/zip") }
        ActivityScenario.launch(MainActivity::class.java).use {
            val id = app.downloads.add(AddRequest("${server.address}/notes.zip", directory = folder.path))
            awaitHere(id, DownloadState.COMPLETED)
            await("notes.zip")
            menuOf("notes.zip", "Unpack")
            val unpacked = File(awaitHere(id, "unpacking") { it.unpacked != null }.unpacked!!)
            assertEquals("hello", File(unpacked, "read me.txt").readText())
            compose.onNodeWithContentDescription("More actions for notes.zip").performClick()
            compose.onNodeWithText("Open unpacked folder").assertIsDisplayed()
            val hostile = app.downloads.add(AddRequest("${server.address}/bad.zip", directory = folder.path, unpack = true))
            awaitHere(hostile, "a refusal") { "Not unpacked" in it.summary }
            assertFalse(File(folder, "up.txt").exists())
        }
    }

    @Test
    fun aFileIsRenamedAndMoved() = runBlocking<Unit> {
        ActivityScenario.launch(MainActivity::class.java).use {
            val id = app.downloads.add(AddRequest("$SERVER/small.bin", filename = "old.bin"))
            awaitHere(id, DownloadState.COMPLETED)
            await("old.bin")
            menuOf("old.bin", "Rename…")
            compose.onNode(hasText("Rename") and !hasSetTextAction() and hasClickAction()).assertIsNotEnabled()
            field("New name of the file").performTextReplacement("new.bin")
            compose.onNode(hasText("Rename") and hasClickAction()).performClick()
            awaitHere(id, "the new name") { it.filename == "new.bin" }
            await("new.bin")
            awaitGone("New name of the file")
            menuOf("new.bin", "Move to folder…")
            field("Subfolder (optional)").performTextInput("LDM test")
            compose.onNodeWithText("Select").performClick()
            val moved = awaitHere(id, "the new folder") { it.directory == folder.path }
            assertEquals(20_000L, File(moved.path).length())
        }
    }

    @Test
    fun anExpiredLinkIsReplaced() = runBlocking<Unit> {
        val content = ByteArray(3_000_000) { (it * 31 / 7).toByte() }
        server.answer = { path, _ ->
            if (path.startsWith("/new/")) LittleServer.Answer(content) else LittleServer.Answer(ByteArray(0), status = "403 Forbidden")
        }
        ActivityScenario.launch(MainActivity::class.java).use {
            val request = AddRequest("${server.address}/film.bin?expires=5&signature=abc", referrer = "${server.address}/page")
            val id = app.downloads.add(request)
            assertTrue(awaitHere(id, DownloadState.FAILED).needsNewLink)
            compose.waitUntil(20_000) { compose.onAllNodes(hasContentDescription("Get new link")).fetchSemanticsNodes().isNotEmpty() }
            compose.onNodeWithText("film.bin").performClick()
            await("The link has expired")
            compose.onNodeWithText("Enter new link").performScrollTo().performClick()
            field("Link").performTextInput("${server.address}/new/film.bin")
            compose.onNodeWithText("Continue").performClick()
            assertEquals(content.size.toLong(), File(awaitHere(id, DownloadState.COMPLETED).path).length())
        }
    }

    @Test
    fun aLoginIsAskedForAndKept() = runBlocking<Unit> {
        val expected = "Authorization: Basic " + Base64.getEncoder().encodeToString("anna:secret".toByteArray())
        server.answer = { _, headers ->
            if (headers.any { it.equals(expected, ignoreCase = true) }) {
                LittleServer.Answer("private".toByteArray())
            } else {
                LittleServer.Answer(ByteArray(0), status = "401 Unauthorized", headers = "WWW-Authenticate: Basic realm=\"x\"\r\n")
            }
        }
        ActivityScenario.launch(MainActivity::class.java).use {
            val id = app.downloads.add(AddRequest("${server.address}/private.bin"))
            awaitHere(id, DownloadState.FAILED)
            await("private.bin")
            compose.waitUntil(20_000) { compose.onAllNodes(hasContentDescription("Add login")).fetchSemanticsNodes().isNotEmpty() }
            compose.onNodeWithContentDescription("Add login").performClick()
            field("Name").performTextInput("anna")
            field("Password").performTextInput("secret")
            compose.onNodeWithText("Save").performClick()
            assertEquals("private", File(awaitHere(id, DownloadState.COMPLETED).path).readText())
            assertEquals(listOf("anna"), app.downloads.engine().logins().map { it.username })
        }
    }

    @Test
    fun linksOnAPageBecomeDownloads() = runBlocking<Unit> {
        val page = "<title>LDM test</title><a href='a.bin'>First</a><a href='b.bin'>Second</a><a href='/about'>About</a>"
        server.answer = { path, _ ->
            if (path == "/page") LittleServer.Answer(page.toByteArray(), "text/html") else LittleServer.Answer(path.toByteArray())
        }
        ActivityScenario.launch(MainActivity::class.java).use {
            mainMenu("Links on a page…")
            field("Address of the page").performTextInput("${server.address}/page")
            compose.onNodeWithText("Show links").performClick()
            await("0 of 3 chosen")
            compose.onNodeWithText("0 of 3 chosen").performClick()
            compose.onNodeWithText("Add 2").performClick()
            await("a.bin")
            for (download in app.downloads.engine().list()) {
                assertEquals(folder.path, awaitHere(download.id, DownloadState.COMPLETED).directory)
            }
            assertEquals("/b.bin", File(folder, "b.bin").readText())
        }
    }

    @Test
    fun aPatternAddsMany() = runBlocking<Unit> {
        server.answer = { path, _ -> LittleServer.Answer(path.toByteArray()) }
        ActivityScenario.launch(MainActivity::class.java).use {
            await("No downloads")
            compose.onNodeWithText("Add download").performScrollTo().performClick()
            field("Links").performTextInput("${server.address}/part-[08-11].bin")
            await("4 links")
            compose.onNodeWithText("Show").performClick()
            compose.onNodeWithText("part-10.bin").assertIsDisplayed()
            compose.onNodeWithText("Done").performClick()
            compose.onNodeWithText("Add").performClick()
            await("part-11.bin")
            assertEquals(listOf("part-08.bin", "part-09.bin", "part-10.bin", "part-11.bin"), app.downloads.engine().list().map { it.filename })
        }
    }

    @Test
    fun aSecondCopyIsAskedAbout() = runBlocking<Unit> {
        ActivityScenario.launch(MainActivity::class.java).use {
            awaitHere(app.downloads.add(AddRequest("$SERVER/small.bin")), DownloadState.COMPLETED)
            for (again in listOf(false, true)) {
                compose.waitUntil(20_000) { compose.onAllNodes(hasContentDescription("Add download")).fetchSemanticsNodes().isNotEmpty() }
                compose.onNodeWithContentDescription("Add download").performClick()
                field("Links").performTextInput("$SERVER/small.bin")
                compose.onNodeWithText("Add").performClick()
                await("Already in the list")
                compose.onNodeWithText(if (again) "Download again" else "Skip").performClick()
                awaitGone("Already in the list")
                if (!again) {
                    // Shows the one that is there.
                    compose.waitUntil(20_000) { compose.onAllNodes(hasContentDescription("Back")).fetchSemanticsNodes().isNotEmpty() }
                    compose.onNodeWithContentDescription("Back").performClick()
                    assertEquals(1, app.downloads.engine().list().size)
                }
            }
            await("small (1).bin")
        }
    }

    @Test
    fun theProxyOfTheSystemIsUsed() = runBlocking<Unit> {
        server.answer = { path, _ -> LittleServer.Answer("through the proxy to $path".toByteArray()) }
        shell("settings put global http_proxy ${server.address.removePrefix("http://")}")
        try {
            ActivityScenario.launch(MainActivity::class.java).use {
                compose.waitUntil(20_000) { app.getSystemService(ConnectivityManager::class.java).defaultProxy != null }
                // The engine believes what it knows for five seconds.
                Thread.sleep(6_000)
                val id = app.downloads.add(AddRequest("http://files.example/a.bin"))
                val text = File(awaitHere(id, DownloadState.COMPLETED).path).readText()
                assertEquals("through the proxy to http://files.example/a.bin", text)
            }
        } finally {
            shell("settings put global http_proxy :0")
        }
    }

    @Test
    fun aCopiedLinkIsOfferedOnce() {
        val copy = { text: String ->
            app.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("", text))
        }
        ActivityScenario.launch(MainActivity::class.java).use {
            await("No downloads")
            it.onActivity { copy("https://files.example/film.mp4") }
        }
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.waitUntil(20_000) {
                compose.onAllNodes(hasText("There is a link in the clipboard")).fetchSemanticsNodes().isNotEmpty() ||
                    !Clipboard.looksLikeLink(Clipboard.description(app) ?: return@waitUntil false)
            }
            val offers = compose.onAllNodes(hasText("There is a link in the clipboard")).fetchSemanticsNodes().isNotEmpty()
            assumeTrue("this device does not recognise links", offers)
            compose.onNodeWithText("Add").performClick()
            await("https://files.example/film.mp4")
            compose.onNodeWithText("Cancel").performClick()
        }
        ActivityScenario.launch(MainActivity::class.java).use {
            await("No downloads")
            Thread.sleep(1_000)
            awaitGone("There is a link in the clipboard")
            it.onActivity { copy("no link at all") }
        }
    }

    @Test
    fun categoriesFilterAndSort() = runBlocking<Unit> {
        server.answer = { path, _ -> LittleServer.Answer(path.toByteArray()) }
        app.downloads.engine().updateSettings(SettingsChange(sortIntoFolders = true))
        ActivityScenario.launch(MainActivity::class.java).use {
            val picture = app.downloads.add(AddRequest("${server.address}/a.jpg"))
            val document = app.downloads.add(AddRequest("${server.address}/b.pdf"))
            assertEquals(File(Folders.downloads, "Pictures").path, awaitHere(picture, DownloadState.COMPLETED).directory)
            awaitHere(document, DownloadState.COMPLETED)
            await("b.pdf")
            compose.onAllNodesWithText("Pictures").onFirst().performClick()
            awaitGone("b.pdf")
            compose.onNodeWithText("a.jpg").assertIsDisplayed()
            compose.onAllNodesWithText("Pictures").onFirst().performClick()
            await("b.pdf")
        }
    }

    @Test
    fun licensesCanBeRead() = runBlocking<Unit> {
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onAllNodesWithText("Settings").onFirst().performClick()
            compose.onNodeWithText("About").performScrollTo().performClick()
            for ((project, line) in listOf(
                "Libre Download Manager" to "GNU GENERAL PUBLIC LICENSE",
                "Libraries of the engine" to "written in Rust",
                "Libraries and symbols of the app" to "Material Symbols",
                "FFmpeg" to "GNU LESSER GENERAL PUBLIC LICENSE",
                "QuickJS‑ng" to "Permission is hereby granted",
            )) {
                compose.onNodeWithText(project).performScrollTo().performClick()
                compose.waitUntil(10_000) {
                    compose.onAllNodesWithText(line, substring = true).fetchSemanticsNodes().isNotEmpty()
                }
                compose.onNodeWithContentDescription("Back").performClick()
            }
            for (licenses in Licenses.entries) assertTrue(licenses.name, licenses.read(app).joinToString().length > 500)
        }
    }

    @Test
    fun allSettingsOpen() = runBlocking<Unit> {
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onAllNodesWithText("Settings").onFirst().performClick()
            for ((group, content) in listOf(
                "General" to "Sort into folders",
                "Speed and times" to "Slow mode now",
                "Network" to "Only over Wi‑Fi",
                "Torrents" to "Ask more trackers",
                "About" to "Source code",
            )) {
                compose.onNodeWithText(group).performScrollTo().performClick()
                compose.onNodeWithText(content).performScrollTo().assertIsDisplayed()
                compose.onNodeWithContentDescription("Back").performClick()
            }
            compose.onNodeWithText("Network").performScrollTo().performClick()
            compose.onNodeWithText("Same as the system").performClick()
            compose.onNodeWithText("Manual").performClick()
            field("Address").performScrollTo().performTextReplacement("nonsense://")
            compose.onNodeWithText("Apply").assertIsNotEnabled()
            field("Address").performTextReplacement("socks5://127.0.0.1:1")
            compose.onNodeWithText("Apply").performClick()
            await("socks5://127.0.0.1:1")
            compose.onNodeWithText("socks5://127.0.0.1:1").performClick()
            compose.onNodeWithText("Same as the system").performScrollTo().performClick()
            compose.onNodeWithText("Apply").performClick()
            await("Same as the system")
        }
    }
}
