package io.github.habibium.libredownloadmanager

import androidx.annotation.StringRes
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.EngineStatus
import io.github.habibium.libredownloadmanager.engine.Settings
import io.github.habibium.libredownloadmanager.engine.TimeWindow
import java.time.DayOfWeek
import java.time.ZonedDateTime

/** What waits for a time, and for which one. All times are Unix seconds. */
object Plans {
    /** Null if a free place is all that the download needs. */
    fun startOf(download: Download, status: EngineStatus, now: ULong): ULong? {
        if (download.state != DownloadState.QUEUED) return null
        return listOfNotNull(download.startAt, status.waitsUntil).filter { it > now }.maxOrNull()
    }

    /** Whether there is something to do now. What only waits for its time needs neither a job nor a notification. */
    fun isWorking(downloads: List<Download>, status: EngineStatus, now: ULong): Boolean =
        downloads.any { it.canPause && startOf(it, status, now) == null }

    /** When the next one may start. The end of the closed hours may also bring those that wait for longer. */
    fun nextStart(downloads: List<Download>, status: EngineStatus, now: ULong): ULong? =
        downloads.mapNotNull { startOf(it, status, now) }.minOrNull()

    /** One in the morning, when most people need neither their phone nor their connection. */
    fun suggestion(now: ZonedDateTime): ZonedDateTime {
        val today = now.toLocalDate().atTime(1, 0).atZone(now.zone)
        return if (today > now) today else now.toLocalDate().plusDays(1).atTime(1, 0).atZone(now.zone)
    }
}

/** Tells why nothing runs, or why it is slow. */
sealed interface PlanBanner {
    data class Waiting(val until: ULong) : PlanBanner
    data class Slow(val limit: ULong, val canTurnOff: Boolean) : PlanBanner

    companion object {
        /** [waits] tells whether something is queued without a time of its own. */
        fun of(status: EngineStatus, settings: Settings, waits: Boolean, runs: Boolean): List<PlanBanner> = listOfNotNull(
            status.waitsUntil?.takeIf { waits }?.let(::Waiting),
            if (status.isSlow && runs) Slow(settings.slowLimit, canTurnOff = settings.slowNow) else null,
        )
    }
}

private fun bitOf(day: DayOfWeek) = 1 shl (day.value - 1)

operator fun TimeWindow.contains(day: DayOfWeek) = days.toInt() and bitOf(day) != 0

/** The last day stays, because a window without any would never open. */
fun TimeWindow.toggle(day: DayOfWeek): TimeWindow {
    val new = days.toInt() xor bitOf(day)
    return if (new == 0) this else copy(days = new.toUByte())
}

/** What the two times do not say by themselves. */
@get:StringRes
val TimeWindow.hint: Int?
    get() = when {
        from == to -> R.string.whole_day
        to < from -> R.string.ends_next_day
        else -> null
    }
