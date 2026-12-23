package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.Connection
import io.github.habibium.libredownloadmanager.engine.Traffic
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.temporal.ChronoUnit
import kotlin.math.ceil

/** What the charts need to know before anything is drawn. */
object ChartData {
    /** The longest history of the engine, in seconds. */
    const val HISTORY = 300
    private val windows = intArrayOf(60, 120, HISTORY)
    private val factors = longArrayOf(1, 2, 3, 4, 5, 6, 8)

    /** The next round number whose half is one, too. */
    fun roundTop(value: Long): Long {
        var step = 1L
        while (true) {
            for (factor in factors) {
                val round = step * factor
                if (round >= value) return round
            }
            if (step > Long.MAX_VALUE / 100) return Long.MAX_VALUE
            step *= 10
        }
    }

    /** The end of the speed axis. A limit far above the curve would flatten it, so it does not count then. */
    fun speedTop(peak: Long, limit: Long): Long =
        roundTop(maxOf(peak, if (showsLimit(peak, limit)) limit else 0, 1000))

    fun showsLimit(peak: Long, limit: Long) = limit > 0 && limit / 3 <= peak

    /** How many seconds a graph covers: few at first, so that a new download does not start with an empty one. */
    fun window(samples: Int): Int = windows.firstOrNull { samples <= it } ?: HISTORY

    /** The part of the file in which [connection] is at the moment, as a cell of the map. */
    fun cellOf(connection: Connection, total: Long, cells: Int): Int? {
        if (total <= 0 || cells == 0) return null
        val position = connection.position.asLong().toDouble() / total
        return (position * cells).toInt().coerceIn(0, cells - 1)
    }

    /** The first byte of a cell and the one after its last. */
    fun stretchOf(cell: Int, total: Long, cells: Int): Pair<Long, Long> {
        fun edge(index: Int) = (total.toDouble() / cells * index).toLong()
        return edge(cell) to edge(cell + 1)
    }

    fun rowsOf(cells: Int, columns: Int): Int = if (columns <= 0) 0 else ceil(cells / columns.toDouble()).toInt()

    /**
     * How many bars there are from one label to the next, so that [labelWidth] fits. Counted from the last bar,
     * which always has one.
     */
    fun labelStep(slot: Float, labelWidth: Float): Int {
        if (slot <= 0f) return Int.MAX_VALUE
        val needed = ceil(labelWidth / slot).toInt().coerceAtLeast(1)
        return intArrayOf(1, 2, 5, 7, 10, 15).firstOrNull { it >= needed } ?: needed
    }
}

/** The traffic of one day in the time zone of the user. */
data class Day(val date: LocalDate = LocalDate.ofEpochDay(0), val downloaded: Long = 0, val uploaded: Long = 0, val files: Long = 0) {
    operator fun plus(other: Day) =
        copy(downloaded = downloaded + other.downloaded, uploaded = uploaded + other.uploaded, files = files + other.files)

    companion object {
        /** The last [count] days, the latest last, also those without traffic. */
        fun last(count: Int, hours: List<Traffic>, now: Instant, zone: ZoneId): List<Day> {
            val today = now.atZone(zone).toLocalDate()
            val days = Array(count) { Day(today.minusDays((count - 1 - it).toLong())) }
            for (hour in hours) {
                val date = Instant.ofEpochSecond(hour.hour.toLong()).atZone(zone).toLocalDate()
                val index = count - 1 - ChronoUnit.DAYS.between(date, today).toInt()
                if (index !in days.indices) continue
                days[index] += Day(date, hour.downloaded.asLong(), hour.uploaded.asLong(), hour.files.toLong())
            }
            return days.toList()
        }

        fun sum(days: List<Day>): Day = days.reduceOrNull(Day::plus) ?: Day()
    }
}
