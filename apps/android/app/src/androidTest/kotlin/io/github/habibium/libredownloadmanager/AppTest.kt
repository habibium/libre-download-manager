package io.github.habibium.libredownloadmanager

import android.content.ContentValues
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.MediaStore
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDisplayed
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.Priority
import java.io.File
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** The screens, and what other apps can do with this one. */
@RunWith(AndroidJUnit4::class)
class AppTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    @Before
    fun startEmpty() = runBlocking<Unit> {
        // The system's question would cover the screen.
        app.preferences.askedForNotifications = true
        clearDownloads()
    }

    @After
    fun tidyUp() = runBlocking { clearDownloads() }

    private fun await(text: String) = compose.waitUntil(20_000) {
        // A window that takes a new intent is paused for a moment, and does not count as one then.
        compose.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
    }

    private fun intent(action: String, link: String? = null, type: String? = null) =
        Intent(action).setClass(app, AddActivity::class.java).setDataAndType(link?.let(Uri::parse), type)

    private fun menuOf(name: String, entry: String) {
        compose.onNodeWithContentDescription("More actions for $name").performClick()
        compose.onNodeWithText(entry).performClick()
    }

    private fun openForm() {
        await("No downloads")
        compose.onNodeWithText("Add download").performScrollTo().performClick()
    }

    /** Takes minutes, so that it cannot be complete before a slow emulator gets to the end of a test. */
    private suspend fun addSlow(name: String) = app.downloads.add(AddRequest("$SERVER/slow.bin", filename = name, speedLimit = 200_000u))
        .also { id -> awaitDownload(id, "progress") { it.downloaded > 0uL } }

    @Test
    fun addsListsAndDeletes() {
        ActivityScenario.launch(MainActivity::class.java).use {
            openForm()
            compose.onNode(hasText("Add") and !hasText("Add download")).assertIsNotEnabled()
            compose.onNode(hasSetTextAction() and hasText("Links")).performTextInput("$SERVER/small.bin")
            compose.onNodeWithText("High").performScrollTo().performClick()
            compose.onNodeWithText("More options").performScrollTo().performClick()
            compose.onNodeWithText("File name").performScrollTo().performTextInput("from the test.txt")
            compose.onNodeWithText("Checksum").performScrollTo().performTextInput("nonsense")
            compose.onNodeWithText("Add").assertIsNotEnabled()
            compose.onNode(hasSetTextAction() and hasText("Checksum")).performTextReplacement(SMALL)
            compose.onNodeWithText("Add").performClick()
            await("from the test.txt")
            await("20.0\u00a0kB")

            val download = runBlocking { awaitState(app.downloads.items.value.single().id, DownloadState.COMPLETED) }
            assertTrue(File(download.path).exists())
            assertEquals(Priority.HIGH, download.priority)
            assertTrue("compared with the checksum", download.verified)
            menuOf(download.filename, "Delete file…")
            compose.onNodeWithText("Delete").performClick()
            await("No downloads")
            assertFalse(File(download.path).exists())
        }
    }

    @Test
    fun aKeyboardLeavesRoomForTheFormInALowWindow() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE }
            openForm()
            val links = compose.onNode(hasSetTextAction() and hasText("Links"))
            links.performTextInput("$SERVER/small.bin")
            val isThere = { "mInputShown=true" in shell("dumpsys input_method") }
            // A slow device may miss the first request for it.
            repeat(10) {
                if (!isThere()) links.performClick()
                Thread.sleep(500)
            }
            assumeTrue("this device shows no keyboard", isThere())
            // The form moves along with the keyboard.
            compose.waitUntil(10_000) { links.isDisplayed() }
            compose.onNodeWithText("Add").performScrollTo().assertIsDisplayed().performClick()
            await("20.0\u00a0kB")
        }
    }

    @Test
    fun aRemovedDownloadComesBackAndGoesOn() = runBlocking<Unit> {
        ActivityScenario.launch(MainActivity::class.java).use {
            val id = addSlow("kept.bin")
            await("kept.bin")
            menuOf("kept.bin", "Remove from list")
            await("No downloads")
            val paused = awaitState(id, DownloadState.PAUSED)
            compose.onNodeWithText("Undo").performClick()
            await("kept.bin")
            awaitDownload(id, "going on") { it.state == DownloadState.DOWNLOADING && it.downloaded >= paused.downloaded }
        }
    }

    @Test
    fun aRemovalIsFinalOnceTheAppIsLeft() = runBlocking<Unit> {
        val engine = app.downloads.engine()
        ActivityScenario.launch(MainActivity::class.java).use {
            val part = File("${engine.get(addSlow("gone.bin")).path}.part")
            assertTrue(part.exists())
            await("gone.bin")
            menuOf("gone.bin", "Remove from list")
            await("No downloads")
            assertEquals("still there for an undo", 1, engine.list().size)
            it.moveToState(Lifecycle.State.CREATED)
            withTimeout(20.seconds) { while (engine.list().isNotEmpty() || part.exists()) delay(50.milliseconds) }
            // Closing a stopped activity takes 45 seconds.
            it.moveToState(Lifecycle.State.RESUMED)
        }
    }

    @Test
    fun severalDownloadsAreHandledTogether() = runBlocking<Unit> {
        ActivityScenario.launch(MainActivity::class.java).use {
            val ids = listOf(addSlow("first.bin"), addSlow("second.bin"))
            await("second.bin")
            compose.onNodeWithText("first.bin").performTouchInput { longClick() }
            await("1 selected")
            compose.onNodeWithText("second.bin").performClick()
            await("2 selected")
            compose.onNodeWithContentDescription("Priority").performClick()
            compose.onNodeWithText("Low priority").performClick()
            for (id in ids) awaitDownload(id, "low priority") { it.priority == Priority.LOW }
            compose.onNodeWithContentDescription("More options").performClick()
            compose.onNodeWithText("Select…").performClick()
            await("Select downloads")
            compose.onNodeWithContentDescription("Pause").assertIsNotEnabled()
            compose.onNodeWithText("first.bin").performClick()
            await("1 selected")
            compose.onNodeWithText("first.bin").performClick()
            await("All 2")
            compose.onNodeWithText("first.bin").performTouchInput { longClick() }
            compose.onNodeWithContentDescription("Select all").performClick()
            compose.onNodeWithContentDescription("Pause").performClick()
            for (id in ids) awaitState(id, DownloadState.PAUSED)
        }
    }

    @Test
    fun detailsShowWhereTheFileComesFrom() = runBlocking<Unit> {
        ActivityScenario.launch(MainActivity::class.java).use {
            val mirrors = listOf("$SERVER/mirror-a.bin", "$SERVER/mirror-b.bin")
            val id = app.downloads.add(AddRequest("$SERVER/mirrored.bin", mirrors = mirrors))
            // The folder may hold a file of this name.
            val name = awaitDownload(id, "several sources") { it.sources > 1u }.filename
            // Slow enough to look at it, but only now, because a limited download needs no mirrors.
            app.downloads.engine().setSpeedLimit(id, 1_000_000u)
            await(name)
            compose.onNodeWithText(name).performClick()
            await("Average")
            compose.onNode(hasScrollToNodeAction()).performScrollToNode(hasContentDescription("Parts of the file:", substring = true))
            compose.onNode(hasScrollToNodeAction()).performScrollToNode(hasText("Mirror", substring = true))
            compose.onNode(hasScrollToNodeAction()).performScrollToNode(hasText("Can resume"))
        }
    }

    @Test
    fun aFailureOffersWhatHelps() = runBlocking<Unit> {
        ActivityScenario.launch(MainActivity::class.java).use {
            awaitState(app.downloads.add(AddRequest("$SERVER/error-404.bin")), DownloadState.FAILED)
            await("the server answered 404")
            compose.onNode(hasContentDescription("Open website")).assertIsDisplayed()
            compose.onNodeWithText("error-404.bin").performClick()
            await("Nothing is at this address any more")
            compose.onNodeWithText("Open website").assertIsDisplayed()
            compose.onNodeWithText("Retry").assertIsDisplayed()
        }
    }

    @Test
    fun anotherFolderHelpsWhereTheFirstIsClosed() = runBlocking<Unit> {
        ActivityScenario.launch(MainActivity::class.java).use {
            val closed = app.downloads.add(AddRequest("$SERVER/small.bin", directory = "/system/closed", priority = Priority.HIGH))
            awaitState(closed, DownloadState.FAILED)
            compose.waitUntil(20_000) {
                compose.onAllNodes(hasContentDescription("Choose another folder")).fetchSemanticsNodes().isNotEmpty()
            }
            compose.onNodeWithContentDescription("Choose another folder").performClick()
            compose.onNodeWithText("Subfolder (optional)").performTextInput("LDM test")
            compose.onNodeWithText("Select").performClick()
            await("20.0\u00a0kB")
            val moved = app.downloads.engine().list().single()
            assertEquals(Folders.join(Folders.Place.Downloads, "LDM test"), moved.directory)
            assertEquals(Priority.HIGH, moved.priority)
        }
        clearDownloads()
        assertTrue(File(Folders.downloads, "LDM test").delete())
    }

    private fun shareFile(name: String, content: ByteArray): Uri {
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            put(MediaStore.Downloads.MIME_TYPE, "application/x-bittorrent")
        }
        return app.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)!!.also { uri ->
            app.contentResolver.openOutputStream(uri)!!.use { it.write(content) }
        }
    }

    @Test
    fun aTorrentFileFillsInTheForm() {
        val torrent = "d8:announce20:http://127.0.0.1:1/a4:infod6:lengthi5e4:name5:hello12:piece lengthi16384e6:pieces20:" +
            "aaaaaaaaaaaaaaaaaaaa" + "ee"
        val good = shareFile("hello.torrent", torrent.toByteArray())
        val bad = shareFile("page.torrent", "<html>".toByteArray())
        try {
            ActivityScenario.launch<AddActivity>(intent(Intent.ACTION_VIEW, "$good", "application/x-bittorrent")).use {
                await("hello")
                compose.onNodeWithText("Choose files").assertIsDisplayed()
                assertTrue("nothing starts by itself", app.downloads.items.value.isEmpty())
            }
            ActivityScenario.launch<AddActivity>(intent(Intent.ACTION_VIEW, "$bad", "application/x-bittorrent")).use { scenario ->
                compose.waitUntil(20_000) { scenario.state == Lifecycle.State.DESTROYED }
            }
        } finally {
            for (uri in listOf(good, bad)) app.contentResolver.delete(uri, null, null)
        }
    }

    @Test
    fun aMagnetLinkFillsInTheForm() {
        val link = "magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a&dn=Free+Film"
        ActivityScenario.launch<AddActivity>(intent(Intent.ACTION_VIEW, link)).use {
            await("Free Film")
            compose.onNodeWithText("Choose files").assertIsDisplayed()
        }
    }

    @Test
    fun linesWithoutALinkAreLeftOut() {
        ActivityScenario.launch(MainActivity::class.java).use {
            openForm()
            compose.onNode(hasSetTextAction() and hasText("Links"))
                .performTextInput("The two files\n$SERVER/small.bin")
            await("line has no link and is left out")
            compose.onNodeWithText("Add").performClick()
            await("20.0\u00a0kB")
            assertEquals(listOf("small.bin"), app.downloads.items.value.map { it.info.filename })
        }
    }

    @Test
    fun keepsLinksThatCouldNotBeAdded() {
        ActivityScenario.launch(MainActivity::class.java).use {
            openForm()
            compose.onNode(hasSetTextAction() and hasText("Links")).performTextInput("sftp://example.com/a")
            compose.onNodeWithText("Add").performClick()
            await("Only http, https and ftp URLs are supported")
            compose.onNode(hasSetTextAction() and hasText("sftp://example.com/a")).assertIsDisplayed()
        }
    }

    @Test
    fun filtersFollowTheState() = runBlocking<Unit> {
        ActivityScenario.launch(MainActivity::class.java).use {
            val id = addSlow("slow.bin")
            await("slow.bin")
            compose.onNodeWithText("Active 1").performClick()
            compose.onNodeWithText("slow.bin").assertIsDisplayed()
            app.downloads.engine().cancel(id)
            await("No active downloads")
            compose.onNodeWithText("Finished 1").performClick()
            compose.onNodeWithText("slow.bin").assertIsDisplayed()
            compose.onNode(hasContentDescription("Download again")).assertIsDisplayed()
        }
    }

    @Test
    fun sharedTextOffersItsLinks() = runBlocking<Unit> {
        val shared = intent(Intent.ACTION_SEND, type = "text/plain")
            .putExtra(Intent.EXTRA_TEXT, "Look at this: $SERVER/small.bin")
        ActivityScenario.launch<AddActivity>(shared).use { scenario ->
            compose.onNode(hasSetTextAction() and hasText("$SERVER/small.bin")).assertIsDisplayed()
            assertTrue("nothing starts by itself", app.downloads.items.value.isEmpty())
            compose.onNodeWithText("Add").performClick()
            compose.waitUntil(20_000) { scenario.state == Lifecycle.State.DESTROYED }
        }
        awaitState(app.downloads.items.value.single().id, DownloadState.COMPLETED)
    }

    @Test
    fun aNewOfferReachesTheOpenForm() {
        fun offer(link: String) = intent(Intent.ACTION_VIEW, link, "application/zip").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        ActivityScenario.launch<AddActivity>(offer("$SERVER/first.zip")).use {
            await("first.zip")
            app.startActivity(offer("$SERVER/second.zip"))
            await("$SERVER/first.zip\n$SERVER/second.zip")
        }
    }

    @Test
    fun uselessInputIsTurnedAway() {
        for (useless in listOf(
            intent(Intent.ACTION_SEND, type = "text/plain"),
            intent(Intent.ACTION_SEND, type = "text/plain").putExtra(Intent.EXTRA_TEXT, 42),
            intent(Intent.ACTION_SEND, type = "text/plain").putExtra(Intent.EXTRA_TEXT, "javascript:alert(1)"),
            intent(Intent.ACTION_VIEW, "file:///data/data/${app.packageName}/x.zip", "application/zip"),
            intent(Intent.ACTION_VIEW),
            intent("other"),
        )) {
            ActivityScenario.launch<AddActivity>(useless).use { scenario ->
                assertEquals("$useless", Lifecycle.State.DESTROYED, scenario.state)
            }
        }
    }

    @Test
    fun ordinaryLinksStayWithTheBrowser() {
        fun accepts(link: String, type: String?): Boolean {
            val intent = Intent(Intent.ACTION_VIEW).addCategory(Intent.CATEGORY_BROWSABLE)
                .setDataAndType(Uri.parse(link), type)
            return app.packageManager.queryIntentActivities(intent, PackageManager.MATCH_ALL)
                .any { it.activityInfo.packageName == app.packageName }
        }
        assertTrue(accepts("https://example.com/a", "application/zip"))
        assertTrue(accepts("http://example.com/a", "video/mp4"))
        assertFalse(accepts("https://example.com/", null))
        assertFalse(accepts("https://example.com/a.zip", null))
        assertFalse(accepts("https://example.com/", "text/html"))
        assertFalse(accepts("content://example/a", "application/zip"))
        assertTrue(accepts("magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a", null))
        assertTrue(accepts("content://example/a", "application/x-bittorrent"))
        assertFalse(accepts("file:///a.torrent", "application/x-bittorrent"))
    }

    @Test
    fun otherAppsReachOnlyTwoComponents() {
        val flags = PackageManager.GET_ACTIVITIES or PackageManager.GET_SERVICES or PackageManager.GET_RECEIVERS or
            PackageManager.GET_PROVIDERS
        val info = app.packageManager.getPackageInfo(app.packageName, flags)
        val components = listOfNotNull(info.activities, info.services, info.receivers, info.providers).flatMap { it.toList() }
        val reachable = components.filter { it.exported && it.name.startsWith("io.github.habibium") }.map { it.name }
            // Only in debug builds.
            .filter { !it.endsWith(".DemoActivity") }
        assertEquals(setOf(MainActivity::class.java.name, AddActivity::class.java.name), reachable.toSet())
    }

    private companion object {
        /** From `ldm-testserver --sha256 /small.bin`. */
        const val SMALL = "e662af43f6e3f6f76056a24ad65cba4896e818f563090a5e563e5e0b92c142f3"
    }
}
