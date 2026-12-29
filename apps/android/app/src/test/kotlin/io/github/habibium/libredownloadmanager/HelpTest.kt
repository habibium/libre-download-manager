package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.DownloadState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

class HelpTest {
    /** Texts of the engine, from `ldm-engine/src/{source,http,transfer,worker,engine/torrents}.rs`. */
    @Test
    fun everyErrorHasAWayOut() {
        for ((error, step) in listOf(
            "the disk is full" to Step.FreeSpace,
            "no permission to write to the download folder" to Step.ChooseFolder,
            "the download folder is not available" to Step.ChooseFolder,
            "cannot write the file: Input/output error (os error 5)" to Step.ChooseFolder,
            "the server answered 404 Not Found" to Step.OpenWebsite,
            "the server answered 403 Forbidden" to Step.OpenLink,
            "the server returned a web page instead of the file" to Step.OpenLink,
            "the server answered 503 Service Unavailable" to Step.Retry,
            "the server now offers a different file" to Step.StartOver,
            "the file keeps changing on the server" to Step.StartOver,
            "the file does not match its SHA-256 checksum" to Step.StartOver,
            "the server redirects in circles" to Step.OpenWebsite,
            "the server refuses the name or password (401 Unauthorized)" to Step.AddLogin,
            "the server wants a name and a password (530)" to Step.AddLogin,
            "the saved password is only sent over a secure connection (401 Unauthorized)" to Step.EnterLink,
            "the server answered 407 Proxy Authentication Required" to Step.CheckProxy,
            "the proxy wants a name and a password" to Step.CheckProxy,
            "the proxy cannot be reached: 10.0.0.1 does not answer" to Step.CheckProxy,
            "the certificate of example.com has expired" to Step.Retry,
            "yt-dlp does not understand this site at the moment" to Step.CheckPrograms,
            "there is no video on this page" to Step.OpenLink,
            "the site shows this only to users who are logged in" to Step.OpenLink,
            "this video is protected against copying (DRM)" to Step.OpenLink,
            "this channel is not live right now" to Step.Retry,
            "cannot find the server example.com" to Step.Retry,
            "nobody who has this file is online right now (tracker example.org: the server answered 404 Not Found)" to Step.Retry,
            "nobody who is online has the missing parts right now" to Step.Retry,
            "the torrent file is gone, add it once more" to Step.Retry,
            "the files are not at their place any more" to Step.Retry,
        )) {
            assertEquals(error, step, Help.of(error).steps.first())
            assertNotEquals(error, R.string.help_unknown, Help.of(error).text)
        }
        assertEquals(Help(R.string.help_unknown, Step.Retry), Help.of("something new"))
    }

    @Test
    fun withoutALinkNothingNeedsOne() {
        for (error in listOf("the download folder is not available", "the server answered 403 Forbidden", "the server redirects in circles")) {
            val failed = download(1, state = DownloadState.FAILED).copy(url = "", error = error)
            assertFalse(error, Help.of(failed).steps.any { it == Step.OpenLink || it == Step.OpenWebsite })
        }
        val refused = download(1, state = DownloadState.FAILED).copy(url = "", error = "the server redirects in circles")
        assertEquals(listOf(Step.Retry), Help.of(refused).steps)
    }

    @Test
    fun anExpiredLinkIsReplaced() {
        val expired = download(1, state = DownloadState.FAILED).copy(needsNewLink = true, error = "the server answered 403 Forbidden")
        assertEquals(listOf(Step.EnterLink, Step.OpenWebsite, Step.Retry), Help.of(expired).steps)
        val withPage = expired.copy(page = "https://a.test/page")
        assertEquals(Step.GetNewLink, Help.of(withPage).steps.first())
        assertEquals(R.string.help_awaited, Help.of(withPage, isAwaited = true).text)
        val login = expired.copy(error = "the server refuses the name or password (401 Unauthorized)")
        assertEquals(listOf(Step.AddLogin, Step.EnterLink), Help.of(login).steps.filter { it == Step.AddLogin || it == Step.EnterLink })
        assertEquals(Step.AddLogin, Help.of(login).steps.first())
    }

    @Test
    fun numbersOfTheSystemAreLeftOut() {
        assertEquals("cannot write the file: Input/output error", Help.plain("cannot write the file: Input/output error (os error 5)"))
        assertEquals("Failed: a (b) · 3 B", Help.plain("Failed: a (b) · 3 B"))
    }

    @Test
    fun aServerAtHomeNeedsPermissionOnlyIfNobodyAnswers() {
        assertEquals(Step.AllowLocalNetwork, Help.of("10.0.0.2 does not answer", localNetworkBlocked = true).steps.first())
        assertEquals(Step.OpenWebsite, Help.of("the server answered 404 Not Found", localNetworkBlocked = true).steps.first())
    }

    @Test
    fun checksumsAreRecognisedByTheirLength() {
        val sha256 = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
        for (text in listOf(sha256, " ${sha256.uppercase()} ", "sha256:$sha256", "SHA-256:$sha256", "$sha256  file.iso", "SHA256 (file.iso) = $sha256")) {
            assertEquals(text, "sha256:$sha256", Checksum.parse(text))
        }
        assertEquals("md5:00112233445566778899aabbccddeeff", Checksum.parse("00112233445566778899aabbccddeeff"))
        for (text in listOf("", "file.iso", sha256.drop(1), "sha1:$sha256", "g".repeat(64))) assertNull(text, Checksum.parse(text))
    }

    @Test
    fun spaceCountsOnlyWhatIsStillToCome() {
        val needed = Space.neededBy(
            listOf(
                download(1, downloaded = 40, total = 100),
                download(2, state = DownloadState.PAUSED, downloaded = 0, total = 50),
                download(3, state = DownloadState.COMPLETED, downloaded = 100),
                download(4, state = DownloadState.FAILED, downloaded = 1),
                download(5, total = null, downloaded = 9),
            ),
        )
        assertEquals(110, needed)
        assertEquals(0, Space(free = 200, needed).lacking)
        assertEquals(10, Space(free = 100, needed).lacking)
    }
}
