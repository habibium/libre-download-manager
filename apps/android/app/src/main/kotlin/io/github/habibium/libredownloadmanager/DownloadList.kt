package io.github.habibium.libredownloadmanager

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.EngineEvent
import io.github.habibium.libredownloadmanager.engine.EngineStatus
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** Mere progress changes only [info], so that no other part of the screen has to be drawn again. */
@Stable
class DownloadItem(info: Download) {
    val id = info.id
    var info by mutableStateOf(info)
        internal set
}

val DownloadState.isFinished
    get() = this == DownloadState.COMPLETED || this == DownloadState.FAILED || this == DownloadState.CANCELLED

/** Equal only to itself. A flow would otherwise swallow a list in which just the states have changed. */
private class Revision(items: List<DownloadItem>) : List<DownloadItem> by items

/** What the engine has reported. It comes from a thread of the engine, while the user hides entries from another. */
class DownloadList(
    /** The file is there, or it will not come. */
    private val onEnded: (Download) -> Unit = {},
    /** An earlier end does not count any more, because the download has started again or is gone. */
    private val onEndObsolete: (ULong) -> Unit = {},
    /** Unix seconds. */
    private val now: () -> ULong = { (System.currentTimeMillis() / 1000).toULong() },
) {
    private val byId = sortedMapOf<ULong, DownloadItem>()
    private val coming = mutableSetOf<ULong>()
    private val hidden = mutableSetOf<ULong>()
    private val reworked = mutableSetOf<ULong>()
    private val mutableItems = MutableStateFlow(emptyList<DownloadItem>())
    private val mutableBusy = MutableStateFlow(false)
    private val mutableStatus = MutableStateFlow(EngineStatus(waitsUntil = null, isSlow = false))
    private val mutableNextStart = MutableStateFlow<ULong?>(null)

    /** Newest first. Changes only when a download comes, goes, or changes in more than its progress. */
    val items: StateFlow<List<DownloadItem>> = mutableItems

    /** Whether anything is running, queued or being sent, apart from what is planned for later. */
    val busy: StateFlow<Boolean> = mutableBusy
    val status: StateFlow<EngineStatus> = mutableStatus

    /** When the next planned download may start, in Unix seconds. */
    val nextStart: StateFlow<ULong?> = mutableNextStart

    @Synchronized
    fun receive(event: EngineEvent) {
        when (event) {
            is EngineEvent.Snapshot -> {
                byId.keys.retainAll(event.downloads.mapTo(HashSet()) { it.id })
                event.downloads.forEach(::put)
                mutableStatus.value = event.status
            }
            is EngineEvent.Added -> put(event.download)
            is EngineEvent.Updated -> if (!put(event.download)) return
            is EngineEvent.Removed -> {
                byId.remove(event.id)
                coming.remove(event.id)
                hidden.remove(event.id)
                reworked.remove(event.id)
                onEndObsolete(event.id)
            }
            is EngineEvent.SettingsChanged -> return
            is EngineEvent.StatusChanged -> mutableStatus.value = event.status
        }
        publish()
    }

    /** Entries that are about to be removed, unless the user thinks better of it. */
    @Synchronized
    fun hide(ids: Set<ULong>) {
        hidden += ids
        publish()
    }

    @Synchronized
    fun show(ids: Set<ULong>) {
        hidden -= ids
        publish()
    }

    private fun publish() {
        mutableItems.value = Revision(byId.values.filter { it.id !in hidden }.reversed())
        lookAtClock()
    }

    /** Call this when a planned moment has come. The engine itself may be on hold and not notice. */
    @Synchronized
    fun lookAtClock() {
        val downloads = byId.values.map { it.info }
        val status = mutableStatus.value
        // First, so that whoever sees that there is nothing to do also knows when it goes on.
        mutableNextStart.value = Plans.nextStart(downloads, status, now())
        mutableBusy.value = Plans.isWorking(downloads, status, now())
    }

    /** False if this was mere progress. */
    private fun put(download: Download): Boolean {
        val item = byId[download.id]
        val old = item?.info
        if (item == null) byId[download.id] = DownloadItem(download) else item.info = download
        // While a finished file is unpacked or moved, it neither comes nor ends once more.
        val isReworked = download.state == DownloadState.PROCESSING && (old?.hasFile == true || download.id in reworked)
        if (isReworked) {
            reworked += download.id
        } else if (reworked.remove(download.id)) {
            // As it was before.
        } else if (download.canPause && !download.hasFile) {
            if (coming.add(download.id) && old != null) onEndObsolete(download.id)
        } else if (coming.remove(download.id)) {
            onEnded(download)
        }
        return old == null || old.outline != download.outline
    }

    /** What decides where a download is listed and what can be done with it. */
    private val Download.outline
        get() = listOf(state, filename, directory, category, startAt, priority, needsNewLink, isPage, unpacked)
}
