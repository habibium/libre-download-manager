package io.github.habibium.libredownloadmanager

import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.Priority
import io.github.habibium.libredownloadmanager.engine.SettingsChange
import java.io.File
import java.net.InetSocketAddress
import java.net.Socket
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** The engine on a real device: shared storage, certificates and the loss of the network. */
@RunWith(AndroidJUnit4::class)
class EngineTest {
    @Before
    fun startEmpty() = runBlocking {
        // Without a window, only this lets the engine run.
        app.background.visible.value = true
        clearDownloads()
    }

    @After
    fun tidyUp() = runBlocking {
        shell("svc wifi enable")
        shell("svc data enable")
        clearDownloads()
        app.background.visible.value = false
    }

    private suspend fun add(url: String, name: String? = null, limit: Int = 0) =
        app.downloads.add(AddRequest(url = url, filename = name, speedLimit = limit.toULong()))

    private suspend fun fetch(url: String, name: String? = null, patience: Duration = 30.seconds): Download =
        awaitState(add(url, name), DownloadState.COMPLETED, patience)

    private suspend fun failure(url: String, patience: Duration = 30.seconds): String =
        awaitState(add(url), DownloadState.FAILED, patience).error.orEmpty()

    private suspend fun awaitWaiting(reason: Waiting?) = withTimeout(30.seconds) { app.waiting.first { it == reason } }

    @Test
    fun savesToThePublicDownloadFolder() = runBlocking {
        val download = fetch("$SERVER/plain.bin")
        val file = File(download.path)
        assertEquals(Folders.downloads, file.parentFile)
        assertEquals(50_000_000L, file.length())
        assertEquals(PLAIN, sha256(file))
        assertFalse(File("${file.path}.part").exists())
        assertTrue(shell("ls /sdcard/Download").contains(file.name))
    }

    @Test
    fun pausesAndResumesWithoutLoss() = runBlocking {
        val id = add("$SERVER/plain.bin", limit = 20_000_000)
        val engine = app.downloads.engine()
        for (step in 1..2) {
            awaitDownload(id, "progress") { it.downloaded > (step * 12_000_000).toULong() }
            val paused = engine.pause(id)
            assertEquals(DownloadState.PAUSED, paused.state)
            assertTrue(paused.downloaded > (step * 12_000_000).toULong())
            engine.resume(id)
        }
        engine.setSpeedLimit(id, 0u)
        assertEquals(PLAIN, sha256(File(awaitState(id, DownloadState.COMPLETED).path)))
    }

    @Test
    fun neverOverwrites() = runBlocking {
        val first = fetch("$SERVER/small.bin")
        val second = fetch("$SERVER/small.bin")
        assertEquals(listOf("small.bin", "small (1).bin"), listOf(first.filename, second.filename))

        // The app may not even read this one.
        shell("cp /system/etc/hosts /sdcard/Download/foreign.bin")
        try {
            val third = fetch("$SERVER/small.bin", "foreign.bin")
            assertEquals("foreign (1).bin", third.filename)
            assertEquals(20_000L, File(third.path).length())
            assertEquals(shell("cat /system/etc/hosts"), shell("cat /sdcard/Download/foreign.bin"))
        } finally {
            shell("rm /sdcard/Download/foreign.bin")
        }
    }

    @Test
    fun unusualNamesWork() = runBlocking {
        val names = mapOf(
            "name-unicode" to "বাংলা naïve ☕.zip",
            "name-quoted" to "annual _final_ report 2026.pdf",
            "name-evil" to "evil.sh",
            "caf%C3%A9%20menu.bin" to "café menu.bin",
        )
        for ((path, name) in names) assertEquals(name, fetch("$SERVER/$path").filename)
        for (name in listOf("a:b*c?.txt", ".hidden", "x".repeat(300) + ".bin", "tail. ", "😀 100%.bin", "con.txt")) {
            val download = fetch("$SERVER/small.bin", name)
            assertEquals(download.filename, 20_000L, File(download.path).length())
        }
    }

    @Test
    fun otherFoldersWork() = runBlocking {
        val folder = Folders.join(Folders.Place.Documents, "LDM test/inner")
        val id = app.downloads.add(AddRequest(url = "$SERVER/small.bin", directory = folder))
        assertEquals("$folder/small.bin", awaitState(id, DownloadState.COMPLETED).path)
        clearDownloads()
        assertTrue(File(Folders.root(Folders.Place.Documents), "LDM test").deleteRecursively())
    }

    @Test
    fun refusesOtherLinks() {
        for (link in listOf("sftp://example.com/a", "file:///etc/hosts", "nonsense")) {
            assertThrows(link, EngineException.Invalid::class.java) { runBlocking { add(link) } }
        }
    }

    @Test
    fun explainsWhatTheServerSays() = runBlocking {
        assertTrue(failure("$SERVER/error-404.bin").contains("404"))
        assertTrue(failure("$SERVER/redirect-loop").contains("redirect"))
    }

    @Test
    fun mirrorsAndChecksumsWork() = runBlocking {
        val mirrors = listOf("mirror-a", "mirror-b", "mirror-damaged").map { "$SERVER/$it.bin" }
        val request = AddRequest("$SERVER/mirrored.bin", mirrors = mirrors, checksum = "sha256:$MIRRORED")
        val id = app.downloads.add(request)
        awaitDownload(id, "several sources") { it.sources > 1u }
        val done = awaitState(id, DownloadState.COMPLETED)
        assertTrue(done.verified)
        assertEquals(MIRRORED, sha256(File(done.path)))
        assertEquals(4, app.downloads.details(id)?.sources?.size)

        val wrong = app.downloads.add(AddRequest("$SERVER/small.bin", checksum = "sha256:$MIRRORED"))
        val error = awaitState(wrong, DownloadState.FAILED).error.orEmpty()
        assertEquals(error, Step.StartOver, Help.of(error).steps.first())
    }

    @Test
    fun aHigherPriorityTakesThePlaceOfALowerOne() = runBlocking {
        val engine = app.downloads.engine()
        val places = engine.settings().maxConcurrent
        engine.updateSettings(SettingsChange(maxConcurrent = 1u))
        try {
            val low = app.downloads.add(AddRequest("$SERVER/slow.bin", priority = Priority.LOW))
            awaitDownload(low, "progress") { it.downloaded > 0uL }
            val high = app.downloads.add(AddRequest("$SERVER/background.bin", priority = Priority.HIGH))
            awaitDownload(high, "progress") { it.downloaded > 0uL }
            awaitState(low, DownloadState.QUEUED)
            engine.pause(high)
            awaitDownload(low, "going on") { it.state == DownloadState.DOWNLOADING }
        } finally {
            engine.updateSettings(SettingsChange(maxConcurrent = places))
        }
        Unit
    }

    @Test
    fun removingDeletesWhatWasAsked() = runBlocking {
        val engine = app.downloads.engine()
        val kept = fetch("$SERVER/small.bin", "kept.bin")
        val deleted = fetch("$SERVER/small.bin", "deleted.bin")
        val id = add("$SERVER/slow.bin")
        awaitDownload(id, "progress") { it.downloaded > 0uL }
        val unfinished = engine.get(id)
        engine.remove(kept.id, deleteFile = false)
        engine.remove(deleted.id, deleteFile = true)
        engine.remove(id, deleteFile = false)
        assertTrue(File(kept.path).delete())
        assertFalse(File(deleted.path).exists())
        assertFalse(File("${unfinished.path}.part").exists())
    }

    @Test
    fun aLostNetworkCostsNothing() = runBlocking {
        val id = add("$SERVER/plain.bin", limit = 10_000_000)
        awaitDownload(id, "progress") { it.downloaded > 5_000_000uL }
        shell("svc wifi disable")
        shell("svc data disable")
        val held = awaitState(id, DownloadState.QUEUED)
        assertEquals(Waiting.Network, app.waiting.value)
        assertTrue(held.downloaded > 5_000_000uL)
        delay(1.seconds)
        assertEquals(held.downloaded, app.downloads.engine().get(id).downloaded)

        shell("svc data enable")
        shell("svc wifi enable")
        app.downloads.engine().setSpeedLimit(id, 0u)
        assertEquals(PLAIN, sha256(File(awaitState(id, DownloadState.COMPLETED).path)))
    }

    @Test
    fun meteredNetworksAreAvoidedOnRequest() = runBlocking {
        shell("svc wifi disable")
        // Returns before Wi-Fi is off, and mobile data takes another moment.
        app.preferences.setUnmeteredOnly(true)
        awaitWaiting(Waiting.Unmetered)
        app.preferences.setUnmeteredOnly(false)
        awaitWaiting(null)
        val id = add("$SERVER/plain.bin", limit = 10_000_000)
        awaitDownload(id, "progress") { it.downloaded > 1_000_000uL }
        app.preferences.setUnmeteredOnly(true)
        awaitWaiting(Waiting.Unmetered)
        awaitState(id, DownloadState.QUEUED)
        shell("svc wifi enable")
        app.downloads.engine().setSpeedLimit(id, 0u)
        assertEquals(PLAIN, sha256(File(awaitState(id, DownloadState.COMPLETED).path)))
    }

    @Test
    fun certificatesAreChecked() = runBlocking {
        assumeTrue("needs the internet", online("badssl.com"))
        // The engine waits 20 seconds for each step of a connection, and then tries again.
        val patience = 90.seconds
        val good = fetch("https://sha256.badssl.com/icons/favicon-green.ico", patience = patience)
        assertTrue(File(good.path).length() > 0)
        val expected = mapOf(
            "expired" to "expired",
            "wrong.host" to "does not belong",
            "self-signed" to "not trusted",
            "untrusted-root" to "not trusted",
        )
        for ((host, reason) in expected) {
            val error = failure("https://$host.badssl.com/icons/favicon-red.ico", patience)
            assertTrue("$host: $error", error.contains("certificate") && error.contains(reason))
        }
    }

    private fun online(host: String) = runCatching { Socket().use { it.connect(InetSocketAddress(host, 443), 5_000) } }.isSuccess

    private companion object {
        /** From `ldm-testserver --sha256 /plain.bin`. */
        const val PLAIN = "246171527e16581ae3c3cff49412cf9ffb990e65d097bdd8c94d61bcef276954"
        const val MIRRORED = "5f61632fe7fbebebd225f4d3a535b5550e3fecc79e8d8e24f4e7d5d25210b3cf"
    }
}
