package io.github.habibium.libredownloadmanager

import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.EngineInterface
import io.github.habibium.libredownloadmanager.engine.Kind
import io.github.habibium.libredownloadmanager.engine.SettingsChange
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** Needs `cargo run -p ldm-torrent --example offer` and the ports that it names. Skipped without. */
@RunWith(AndroidJUnit4::class)
class TorrentTest {
    private lateinit var engine: EngineInterface

    @Before
    fun startEmpty() = runBlocking {
        assumeTrue("no torrents on offer", isOffered())
        app.background.visible.value = true
        clearDownloads()
        engine = app.downloads.engine()
    }

    @After
    fun tidyUp() = runBlocking {
        shell("svc wifi enable")
        clearDownloads()
        app.background.visible.value = false
    }

    private fun isOffered() = try {
        (URL(FOLDER).openConnection() as HttpURLConnection).responseCode == HttpURLConnection.HTTP_OK
    } catch (_: java.io.IOException) {
        false
    }

    @Test
    fun fetchesTheChosenFilesAndMoreLater() = runBlocking {
        val preview = engine.inspect(TorrentSource.Link(FOLDER))
        val slides = preview.files.filter { it.path.startsWith("Slides/") }
        assertEquals(2, slides.size)
        val one = slides.first()
        val id = app.downloads.add(AddRequest(FOLDER, files = listOf(one.index)))
        val seeding = awaitState(id, DownloadState.SEEDING)
        assertEquals(Kind.TORRENT, seeding.kind)
        assertTrue(seeding.verified && seeding.hasFile)
        assertEquals(one.size.toLong(), File(seeding.path, one.path).length())
        assertFalse(File(seeding.path, slides.last().path).exists())
        assertTrue("others still get it", app.downloads.busy.value)

        engine.selectFiles(id, slides.map { it.index })
        awaitDownload(id, "the second file") { it.total == slides.sumOf { file -> file.size } && it.state == DownloadState.SEEDING }
        for (file in slides) assertEquals(file.size.toLong(), File(seeding.path, file.path).length())
        assertEquals(DownloadState.COMPLETED, engine.pause(id).state)
        assertFalse(app.downloads.busy.value)
    }

    @Test
    fun aRestartedTorrentGoesOnWhereItStopped() = runBlocking {
        val id = app.downloads.add(AddRequest(FOLDER, speedLimit = 20_000_000u))
        awaitDownload(id, "progress") { it.downloaded > 20_000_000uL }
        val paused = engine.pause(id)
        assertEquals(DownloadState.PAUSED, paused.state)
        engine.resume(id)
        engine.setSpeedLimit(id, 0u)
        val done = awaitState(id, DownloadState.SEEDING)
        assertTrue("nothing twice", engine.details(id).torrent!!.files.all { it.downloaded == it.size })
        assertTrue(done.downloaded >= paused.downloaded)
    }

    @Test
    fun nothingIsSentOverMeteredNetworks() = runBlocking {
        engine.updateSettings(SettingsChange(seedRatio = 500u))
        try {
            val id = app.downloads.add(AddRequest(FOLDER, files = listOf(engine.inspect(TorrentSource.Link(FOLDER)).files.last().index)))
            awaitState(id, DownloadState.SEEDING)
            app.preferences.setUnmeteredOnly(true)
            shell("svc wifi disable")
            withTimeout(30.seconds) { app.waiting.first { it == Waiting.Unmetered } }
            awaitDownload(id, "silence") { it.connections == 0u && engine.details(id).torrent!!.peers.isEmpty() }
            assertTrue("goes on with Wi-Fi", app.downloads.busy.value)
        } finally {
            engine.updateSettings(SettingsChange(seedRatio = 100u))
        }
    }

    private companion object {
        const val FOLDER = "http://127.0.0.1:8802/folder.torrent"
    }
}
