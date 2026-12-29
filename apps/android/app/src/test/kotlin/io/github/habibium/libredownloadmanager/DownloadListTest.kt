package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.EngineEvent
import io.github.habibium.libredownloadmanager.engine.EngineStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class DownloadListTest {
    private val ended = mutableListOf<Download>()
    private val obsolete = mutableListOf<ULong>()
    private var now = 1000uL
    private val list = DownloadList(ended::add, obsolete::add) { now }

    private fun snapshot(vararg downloads: Download) =
        list.receive(EngineEvent.Snapshot(downloads.toList(), sampleSettings, freeStatus))

    private fun names() = list.items.value.map { it.info.filename }

    @Test
    fun newestComesFirst() {
        snapshot(download(1), download(2))
        list.receive(EngineEvent.Added(download(3)))
        assertEquals(listOf("file-3.bin", "file-2.bin", "file-1.bin"), names())
        list.receive(EngineEvent.Removed(2u))
        assertEquals(listOf("file-3.bin", "file-1.bin"), names())
    }

    @Test
    fun progressTouchesOnlyItsOwnRow() {
        snapshot(download(1), download(2))
        val before = list.items.value
        val row = before.last()
        list.receive(EngineEvent.Updated(download(1, downloaded = 50)))
        assertSame(before, list.items.value)
        assertSame(row, list.items.value.last())
        assertEquals(50uL, row.info.downloaded)

        list.receive(EngineEvent.Updated(download(1, state = DownloadState.PAUSED, downloaded = 50)))
        assertNotSame(before, list.items.value)
        assertSame(row, list.items.value.last())
    }

    @Test
    fun aSecondSnapshotReplacesTheFirst() {
        snapshot(download(1), download(2))
        snapshot(download(2, state = DownloadState.PAUSED), download(4))
        assertEquals(listOf("file-4.bin", "file-2.bin"), names())
    }

    @Test
    fun busyWhileAnythingIsRunningOrQueued() {
        assertFalse(list.busy.value)
        snapshot(download(1, state = DownloadState.COMPLETED), download(2, state = DownloadState.QUEUED))
        assertTrue(list.busy.value)
        list.receive(EngineEvent.Updated(download(2, state = DownloadState.PAUSED)))
        assertFalse(list.busy.value)
        list.receive(EngineEvent.Added(download(3)))
        list.receive(EngineEvent.Removed(3u))
        assertFalse(list.busy.value)
    }

    @Test
    fun whatIsPlannedIsNoWorkUntilItsTimeComes() {
        val planned = download(1, state = DownloadState.QUEUED).copy(startAt = 2000u)
        snapshot(planned, download(2, state = DownloadState.QUEUED).copy(startAt = 3000u))
        assertFalse(list.busy.value)
        assertEquals(2000uL, list.nextStart.value)
        now = 2000uL
        list.lookAtClock()
        assertTrue(list.busy.value)
        assertEquals(3000uL, list.nextStart.value)
        list.receive(EngineEvent.Updated(download(1, state = DownloadState.COMPLETED)))
        assertFalse(list.busy.value)
    }

    @Test
    fun outsideOfTheHoursOnlyWhatRunsAnywayIsWork() {
        snapshot(download(1, state = DownloadState.QUEUED))
        list.receive(EngineEvent.StatusChanged(EngineStatus(waitsUntil = 5000u, isSlow = false)))
        assertFalse(list.busy.value)
        assertEquals(5000uL, list.nextStart.value)
        list.receive(EngineEvent.Updated(download(1, state = DownloadState.DOWNLOADING)))
        assertTrue(list.busy.value)
        assertNull(list.nextStart.value)
    }

    @Test
    fun aChangedPlanOrNameIsMoreThanProgress() {
        snapshot(download(1, state = DownloadState.QUEUED))
        for (changed in listOf<(Download) -> Download>({ it.copy(startAt = 2000u) }, { it.copy(category = "video") }, { it.copy(needsNewLink = true) })) {
            val before = list.items.value
            list.receive(EngineEvent.Updated(changed(before.single().info)))
            assertNotSame(before, list.items.value)
        }
    }

    @Test
    fun unpackingOrMovingAFinishedFileIsNoNewEnd() {
        val done = download(1, state = DownloadState.COMPLETED)
        snapshot(done)
        list.receive(EngineEvent.Updated(done.copy(state = DownloadState.PROCESSING, hasFile = false, canPause = true)))
        list.receive(EngineEvent.Updated(done.copy(state = DownloadState.PROCESSING, hasFile = false, canPause = true, downloaded = 5u)))
        assertTrue(list.busy.value)
        list.receive(EngineEvent.Updated(done))
        assertEquals(emptyList<ULong>(), obsolete)
        assertTrue(ended.isEmpty())
        // Joining picture and sound comes before the end.
        list.receive(EngineEvent.Added(download(2)))
        list.receive(EngineEvent.Updated(download(2, state = DownloadState.PROCESSING)))
        list.receive(EngineEvent.Updated(download(2, state = DownloadState.COMPLETED)))
        assertEquals(listOf(2uL), ended.map { it.id })
    }

    @Test
    fun categoriesNarrowTheListDown() {
        snapshot(download(1, filename = "a.mp4").copy(category = "video"), download(2, filename = "b.zip").copy(category = "archive"), download(3))
        val items = list.items.value
        assertEquals(listOf("a.mp4"), items.matching(Filter.All, "", "video").map { it.info.filename })
        assertEquals(3, items.matching(Filter.All, "").size)
        assertEquals(listOf("video", "archive"), sampleSettings.categories.usedBy(items).map { it.id })
        assertTrue(sampleSettings.categories.usedBy(emptyList()).isEmpty())
    }

    @Test
    fun announcesOnlyWhatEndsWhileWatching() {
        snapshot(download(1, state = DownloadState.COMPLETED), download(2))
        assertTrue(ended.isEmpty())
        list.receive(EngineEvent.Updated(download(2, state = DownloadState.COMPLETED)))
        list.receive(EngineEvent.Updated(download(2, state = DownloadState.COMPLETED)))
        assertEquals(listOf(2uL), ended.map { it.id })
    }

    @Test
    fun anEndCountsUntilTheDownloadIsRestartedOrGone() {
        snapshot(download(1, state = DownloadState.FAILED), download(2, state = DownloadState.COMPLETED))
        list.receive(EngineEvent.Added(download(3)))
        list.receive(EngineEvent.Updated(download(3, downloaded = 5)))
        assertEquals(emptyList<ULong>(), obsolete)
        list.receive(EngineEvent.Updated(download(1, state = DownloadState.QUEUED)))
        list.receive(EngineEvent.Updated(download(1, state = DownloadState.DOWNLOADING)))
        list.receive(EngineEvent.Removed(2u))
        assertEquals(listOf(1uL, 2uL), obsolete)
    }

    @Test
    fun aTorrentHasEndedOnceItIsComplete() {
        snapshot(download(1))
        list.receive(EngineEvent.Updated(download(1, state = DownloadState.SEEDING, downloaded = 100)))
        assertEquals(listOf(DownloadState.SEEDING), ended.map { it.state })
        assertTrue("others still get it", list.busy.value)
        list.receive(EngineEvent.Updated(download(1, state = DownloadState.COMPLETED, downloaded = 100)))
        assertEquals("said once", 1, ended.size)
        assertFalse(list.busy.value)
    }

    @Test
    fun hiddenEntriesComeBackUnlessTheyAreRemoved() {
        snapshot(download(1, state = DownloadState.COMPLETED), download(2, state = DownloadState.COMPLETED), download(3))
        list.hide(setOf(1u, 2u))
        assertEquals(listOf("file-3.bin"), names())
        list.receive(EngineEvent.Updated(download(3, state = DownloadState.PAUSED)))
        assertEquals(listOf("file-3.bin"), names())
        list.receive(EngineEvent.Removed(2u))
        list.show(setOf(1u, 2u))
        assertEquals(listOf("file-3.bin", "file-1.bin"), names())
    }

    @Test
    fun filtersByStateAndName() {
        snapshot(
            download(1, state = DownloadState.COMPLETED, filename = "Holiday.zip"),
            download(2, filename = "holiday.mp4"),
            download(3, state = DownloadState.FAILED, filename = "other.iso"),
        )
        fun found(filter: Filter, search: String = "") = list.items.value.matching(filter, search).map { it.id.toInt() }
        assertEquals(listOf(3, 2, 1), found(Filter.All))
        assertEquals(listOf(2), found(Filter.Active))
        assertEquals(listOf(3, 1), found(Filter.Finished))
        assertEquals(listOf(2, 1), found(Filter.All, "HOLIDAY"))
        assertEquals(emptyList<Int>(), found(Filter.Active, "other"))
    }

    @Test
    fun everyDownloadIsEitherActiveOrFinished() {
        for (state in DownloadState.entries) {
            assertTrue(Filter.All.accepts(state))
            assertTrue(Filter.Active.accepts(state) != Filter.Finished.accepts(state))
        }
    }
}
