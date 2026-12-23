package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.DownloadState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ProgressTest {
    @Test
    fun aSingleDownloadSpeaksForItself() {
        val progress = Progress.of(listOf(download(7, downloaded = 25)), waiting = null)
        assertEquals(7uL, progress.single)
        assertEquals("file-7.bin", progress.title)
        assertEquals("DOWNLOADING 25", progress.text)
        assertEquals(25, progress.percent)
    }

    @Test
    fun severalAreSummedUp() {
        val progress = Progress.of(
            listOf(
                download(1, downloaded = 100, total = 100, speed = 5),
                download(2, downloaded = 0, total = 300, speed = 10),
                download(3, downloaded = 9, total = null),
                download(4, state = DownloadState.QUEUED, total = null),
            ),
            waiting = null,
        )
        assertNull(progress.single)
        assertEquals(4, progress.downloads)
        assertEquals(25, progress.percent)
        assertEquals(15uL, progress.speed)
        assertEquals(1, progress.queued)
        assertEquals(listOf("file-3.bin", "0 % · file-2.bin", "100 % · file-1.bin"), progress.lines)
    }

    @Test
    fun unknownLengthsHaveNoPercentage() {
        assertNull(Progress.of(listOf(download(downloaded = 9, total = null)), waiting = null).percent)
        assertNull(Progress.of(listOf(download(total = 0)), waiting = null).percent)
    }

    @Test
    fun waitingCountsOnlyOnceEverythingHasStopped() {
        val queued = download(1, state = DownloadState.QUEUED)
        assertEquals(Waiting.Network, Progress.of(listOf(queued), Waiting.Network).waiting)
        assertNull(Progress.of(listOf(queued, download(2)), Waiting.Network).waiting)
    }

    @Test
    fun seedingOnlyShowsOnceNothingElseRuns() {
        val seeding = download(1, state = DownloadState.SEEDING, uploadSpeed = 7)
        val both = Progress.of(listOf(seeding, download(2, downloaded = 10)), waiting = null)
        assertEquals("file-2.bin", both.title)
        assertFalse(both.seeding)
        val alone = Progress.of(listOf(seeding, download(3, state = DownloadState.SEEDING, uploadSpeed = 5)), waiting = null)
        assertTrue(alone.seeding)
        assertEquals(12uL, alone.speed)
        assertNull("nothing is missing any more", alone.percent)
    }

    @Test
    fun meteredNetworksCountOnlyIfTheUserMinds() {
        assertNull(waitingFor(Connection.Unmetered, unmeteredOnly = true))
        assertNull(waitingFor(Connection.Metered, unmeteredOnly = false))
        assertEquals(Waiting.Unmetered, waitingFor(Connection.Metered, unmeteredOnly = true))
        assertEquals(Waiting.Network, waitingFor(Connection.None, unmeteredOnly = false))
    }
}
