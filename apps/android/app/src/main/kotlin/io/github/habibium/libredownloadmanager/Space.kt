package io.github.habibium.libredownloadmanager

import android.os.Environment
import io.github.habibium.libredownloadmanager.engine.Download

/** The space on the shared storage, where all folders to choose from are. */
data class Space(val free: Long, val needed: Long) {
    /** What is missing for everything in the list, or 0. */
    val lacking: Long get() = (needed - free).coerceAtLeast(0)

    companion object {
        /** Bytes that the unfinished downloads still lack. Paused ones count, failed and cancelled ones do not. */
        fun neededBy(downloads: List<Download>): Long = downloads
            .filter { !it.state.isFinished && !it.hasFile }
            .sumOf { ((it.total ?: 0uL).asLong() - it.downloaded.asLong()).coerceAtLeast(0) }

        fun free(): Long = Environment.getExternalStorageDirectory().usableSpace
    }
}
