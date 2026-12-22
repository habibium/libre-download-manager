package io.github.habibium.libredownloadmanager

import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.DownloadState
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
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
    fun startEmpty() = runBlocking {
        // The system's question would cover the screen.
        app.preferences.askedForNotifications = true
        clearDownloads()
    }

    @After
    fun tidyUp() = runBlocking { clearDownloads() }

    private fun await(text: String) = compose.waitUntil(20_000) {
        compose.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes().isNotEmpty()
    }

    private fun intent(action: String, link: String? = null, type: String? = null) =
        Intent(action).setClass(app, AddActivity::class.java).setDataAndType(link?.let(Uri::parse), type)

    @Test
    fun addsListsAndRemoves() {
        ActivityScenario.launch(MainActivity::class.java).use {
            await("No downloads")
            compose.onNodeWithText("Add download").performClick()
            compose.onNode(hasText("Add") and !hasText("Add download")).assertIsNotEnabled()
            compose.onNode(hasSetTextAction() and hasText("Links")).performTextInput("$SERVER/small.bin")
            compose.onNodeWithText("File name (optional)").performTextInput("from the test.txt")
            compose.onNodeWithText("Add").performClick()
            await("from the test.txt")
            await("20.0\u00a0kB")

            val download = app.downloads.items.value.single().info
            assertTrue(File(download.path).exists())
            compose.onNodeWithContentDescription("More actions for from the test.txt").performClick()
            compose.onNodeWithText("Remove…").performClick()
            compose.onNodeWithText("Also delete the file").performClick()
            compose.onNodeWithText("Remove").performClick()
            await("No downloads")
            assertFalse(File(download.path).exists())
        }
    }

    @Test
    fun keepsLinksThatCouldNotBeAdded() {
        ActivityScenario.launch(MainActivity::class.java).use {
            await("No downloads")
            compose.onNodeWithText("Add download").performClick()
            compose.onNode(hasSetTextAction() and hasText("Links"))
                .performTextInput("ftp://example.com/a\n$SERVER/small.bin")
            compose.onNodeWithText("Add").performClick()
            await("1 of 2 links could not be added")
            compose.onNode(hasSetTextAction() and hasText("ftp://example.com/a")).assertIsDisplayed()
            assertEquals(listOf("small.bin"), app.downloads.items.value.map { it.info.filename })
        }
    }

    @Test
    fun filtersFollowTheState() = runBlocking {
        ActivityScenario.launch(MainActivity::class.java).use {
            val id = app.downloads.add(AddRequest("$SERVER/slow.bin"))
            await("slow.bin")
            compose.onNodeWithText("Active").performClick()
            compose.onNodeWithText("slow.bin").assertIsDisplayed()
            app.downloads.engine().cancel(id)
            await("No active downloads")
            compose.onNodeWithText("Finished").performClick()
            compose.onNodeWithText("slow.bin").assertIsDisplayed()
            compose.onNode(hasContentDescription("Download again")).assertIsDisplayed()
        }
        Unit
    }

    @Test
    fun sharedTextOffersItsLinks() = runBlocking {
        val shared = intent(Intent.ACTION_SEND, type = "text/plain")
            .putExtra(Intent.EXTRA_TEXT, "Look at this: $SERVER/small.bin")
        ActivityScenario.launch<AddActivity>(shared).use { scenario ->
            compose.onNode(hasSetTextAction() and hasText("$SERVER/small.bin")).assertIsDisplayed()
            assertTrue("nothing starts by itself", app.downloads.items.value.isEmpty())
            compose.onNodeWithText("Add").performClick()
            compose.waitUntil(20_000) { scenario.state == Lifecycle.State.DESTROYED }
        }
        awaitState(app.downloads.items.value.single().id, DownloadState.COMPLETED)
        Unit
    }

    @Test
    fun aNewOfferReachesTheOpenForm() {
        fun offer(link: String) = intent(Intent.ACTION_VIEW, link, "application/zip").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        ActivityScenario.launch<AddActivity>(offer("$SERVER/first.zip")).use {
            await("first.zip")
            app.startActivity(offer("$SERVER/second.zip"))
            compose.waitUntil(20_000) {
                compose.onAllNodes(hasText("$SERVER/first.zip\n$SERVER/second.zip")).fetchSemanticsNodes().isNotEmpty()
            }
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
    }

    @Test
    fun otherAppsReachOnlyTwoComponents() {
        val flags = PackageManager.GET_ACTIVITIES or PackageManager.GET_SERVICES or PackageManager.GET_RECEIVERS or
            PackageManager.GET_PROVIDERS
        val info = app.packageManager.getPackageInfo(app.packageName, flags)
        val components = listOfNotNull(info.activities, info.services, info.receivers, info.providers).flatMap { it.toList() }
        val reachable = components.filter { it.exported && it.name.startsWith("io.github.habibium") }.map { it.name }
        assertEquals(setOf(MainActivity::class.java.name, AddActivity::class.java.name), reachable.toSet())
        val service = ComponentName(app, TransferService::class.java)
        val needed = Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE
        assertEquals(needed, info.services.orEmpty().any { it.name == service.className })
    }
}
