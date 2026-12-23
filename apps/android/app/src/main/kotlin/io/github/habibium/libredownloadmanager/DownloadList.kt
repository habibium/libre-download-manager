package io.github.habibium.libredownloadmanager

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.EngineEvent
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

/** A failed download counts as finished, but retrying it continues where it stopped. */
val Download.hasPartialData get() = state == DownloadState.FAILED && downloaded > 0uL

/** Equal only to itself. A flow would otherwise swallow a list in which just the states have changed. */
private class Revision(items: List<DownloadItem>) : List<DownloadItem> by items

/** What the engine has reported. It comes from a thread of the engine, while the user hides entries from another. */
class DownloadList(
    /** The file is there, or it will not come. */
    private val onEnded: (Download) -> Unit = {},
    /** An earlier end does not count any more, because the download has started again or is gone. */
    private val onEndObsolete: (ULong) -> Unit = {},
) {
    private val byId = sortedMapOf<ULong, DownloadItem>()
    private val coming = mutableSetOf<ULong>()
    private val hidden = mutableSetOf<ULong>()
    private val mutableItems = MutableStateFlow(emptyList<DownloadItem>())
    private val mutableBusy = MutableStateFlow(false)

    /** Newest first. Changes only when a download comes, goes, or gets another state or name. */
    val items: StateFlow<List<DownloadItem>> = mutableItems

    /** Whether anything is running, queued or being sent. */
    val busy: StateFlow<Boolean> = mutableBusy

    @Synchronized
    fun receive(event: EngineEvent) {
        when (event) {
            is EngineEvent.Snapshot -> {
                byId.keys.retainAll(event.downloads.mapTo(HashSet()) { it.id })
                event.downloads.forEach(::put)
            }
            is EngineEvent.Added -> put(event.download)
            is EngineEvent.Updated -> if (!put(event.download)) return
            is EngineEvent.Removed -> {
                byId.remove(event.id)
                coming.remove(event.id)
                hidden.remove(event.id)
                onEndObsolete(event.id)
            }
            is EngineEvent.SettingsChanged -> return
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
        mutableBusy.value = byId.values.any { it.info.canPause }
    }

    /** False if this was mere progress. */
    private fun put(download: Download): Boolean {
        val item = byId[download.id]
        val old = item?.info
        if (item == null) byId[download.id] = DownloadItem(download) else item.info = download
        if (download.canPause && !download.hasFile) {
            if (coming.add(download.id) && old != null) onEndObsolete(download.id)
        } else if (coming.remove(download.id)) {
            onEnded(download)
        }
        return old?.state != download.state || old.filename != download.filename
    }
}
