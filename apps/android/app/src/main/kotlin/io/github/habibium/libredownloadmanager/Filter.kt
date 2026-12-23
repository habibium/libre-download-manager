package io.github.habibium.libredownloadmanager

import androidx.compose.runtime.snapshots.Snapshot
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState

enum class Filter {
    All,
    Active,
    Finished,
    ;

    fun accepts(state: DownloadState) = when (this) {
        All -> true
        Active -> !state.isFinished
        Finished -> state.isFinished
    }
}

// The list itself changes with every state and name. Observing each download as well would draw the whole
// screen again with every step of progress.

fun List<DownloadItem>.matching(filter: Filter, search: String): List<DownloadItem> = Snapshot.withoutReadObservation {
    filter { filter.accepts(it.info.state) && it.info.filename.contains(search, ignoreCase = true) }
}

fun List<DownloadItem>.any(condition: (Download) -> Boolean): Boolean = Snapshot.withoutReadObservation {
    any { item: DownloadItem -> condition(item.info) }
}

/** The state of this moment, without following it. */
fun List<DownloadItem>.infos(): List<Download> = Snapshot.withoutReadObservation { map { it.info } }
