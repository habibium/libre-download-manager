package io.github.habibium.libredownloadmanager

import android.content.Intent
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.Kind
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.PI
import kotlin.math.sin
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Python, yt-dlp and FFmpeg as Android starts them, with a site on this device. */
@RunWith(AndroidJUnit4::class)
class VideoTest {
    @get:Rule
    val compose = createEmptyComposeRule()
    private val server = LittleServer()

    @Before
    fun startEmpty() = runBlocking<Unit> {
        app.preferences.askedForNotifications = true
        clearDownloads()
        assumeTrue("this app came without the programs", app.downloads.fetchesVideos)
        val page = "<html><title>A tone</title><audio src='/tone.wav'></audio></html>".toByteArray()
        server.answer = { path, _ ->
            when (path) {
                "/page" -> LittleServer.Answer(page, "text/html")
                "/tone.wav" -> LittleServer.Answer(tone(), "audio/wav")
                "/empty" -> LittleServer.Answer("<html><title>Nothing</title></html>".toByteArray(), "text/html")
                else -> server.missing
            }
        }
    }

    @After
    fun tidyUp() = runBlocking {
        clearDownloads()
        server.close()
    }

    /** Two seconds of 440 Hz. */
    private fun tone(): ByteArray {
        val rate = 44_100
        val samples = rate * 2
        val buffer = ByteBuffer.allocate(44 + samples * 2).order(ByteOrder.LITTLE_ENDIAN)
        buffer.put("RIFF".toByteArray()).putInt(36 + samples * 2).put("WAVEfmt ".toByteArray())
        buffer.putInt(16).putShort(1).putShort(1).putInt(rate).putInt(rate * 2).putShort(2).putShort(16)
        buffer.put("data".toByteArray()).putInt(samples * 2)
        repeat(samples) { buffer.putShort((sin(2 * PI * 440 * it / rate) * 12_000).toInt().toShort()) }
        return buffer.array()
    }

    private fun await(text: String) = compose.waitUntil(60_000) {
        compose.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
    }

    @Test
    fun theProgramsAnswer() = runBlocking {
        val tools = app.downloads.engine().mediaTools()
        assertTrue("$tools", tools.isReady)
        assertEquals(listOf("yt-dlp", "FFmpeg", "QuickJS"), tools.tools.map { it.name })
        val shipped = tools.tools.first().version.orEmpty()
        assertTrue("$tools", shipped.startsWith("20"))
        // The engine would have fetched it, if the one of the app did not start.
        assertTrue("$tools", File(app.noBackupFilesDir, "programs/yt-dlp").list().orEmpty().none { shipped in it })
    }

    @Test
    fun aSharedPageOffersItsSoundAndBecomesAnMp3() = runBlocking<Unit> {
        val shared = Intent(Intent.ACTION_SEND).setClass(app, AddActivity::class.java).setType("text/plain")
            .putExtra(Intent.EXTRA_TEXT, "Listen to this: ${server.address}/page")
        ActivityScenario.launch<AddActivity>(shared).use { scenario ->
            await("Quality")
            assertTrue("nothing starts by itself", app.downloads.items.value.isEmpty())
            compose.onNodeWithText("Quality").performScrollTo().performClick()
            compose.onNodeWithText("Sound only as MP3").performScrollTo().performClick()
            compose.onNodeWithText("Add").performClick()
            compose.waitUntil(20_000) { scenario.state == Lifecycle.State.DESTROYED }
        }
        ActivityScenario.launch(MainActivity::class.java).use {
            val engine = app.downloads.engine()
            compose.waitUntil(90_000) { engine.list().single().state.isFinished }
            val done = engine.list().single()
            assertEquals(done.error, DownloadState.COMPLETED, done.state)
            assertEquals(Kind.MEDIA, done.kind)
            assertTrue(done.filename, done.filename.endsWith(".mp3"))
            // Of that quality, two seconds have about 45 kB instead of 176.
            assertTrue("${File(done.path).length()}", File(done.path).length() in 10_000..100_000)
        }
    }

    @Test
    fun aPageWithNothingOnItSaysSo() {
        assertThrows(EngineException.NoMedia::class.java) {
            runBlocking { app.downloads.engine().inspectMedia("${server.address}/empty", emptyList()) }
        }
    }
}
