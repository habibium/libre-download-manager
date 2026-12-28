package io.github.habibium.libredownloadmanager

import java.util.Locale
import kotlin.math.min

/** The same words and decimal units as the ready-made texts of the engine, for figures that come without one. */
object Format {
    private val units = arrayOf("B", "kB", "MB", "GB", "TB", "PB")

    fun size(bytes: Long): String {
        var value = bytes.toDouble()
        var unit = 0
        // 999.95 would round up to "1000.0", so units change just before that.
        while (value >= 999.95 && unit < units.lastIndex) {
            value /= 1000
            unit++
        }
        return if (unit == 0) "$bytes B" else "${oneDecimal(value)} ${units[unit]}"
    }

    fun size(bytes: ULong) = size(bytes.toLong().coerceAtLeast(0))

    fun speed(bytesPerSecond: Long) = "${size(bytesPerSecond)}/s"

    fun speed(bytesPerSecond: ULong) = "${size(bytesPerSecond)}/s"

    /** For the axis of a chart, where all figures are round: "20 MB/s". */
    fun round(bytes: Long) = size(bytes).replace(".0 ", " ")

    fun duration(seconds: Long): String {
        val days = seconds / 86_400
        val hours = seconds / 3600 % 24
        val minutes = seconds / 60 % 60
        val rest = seconds % 60
        return when {
            days > 0 -> if (hours == 0L) "$days d" else "$days d $hours h"
            hours > 0 -> if (minutes == 0L) "$hours h" else "$hours h $minutes min"
            minutes >= 10 || minutes > 0 && rest == 0L -> "$minutes min"
            minutes > 0 -> "$minutes min $rest s"
            else -> "$rest s"
        }
    }

    /** "10:35" or "1:02:05", as players show it. */
    fun playingTime(seconds: Long): String {
        val rest = "%02d:%02d".format(Locale.ROOT, seconds / 60 % 60, seconds % 60)
        return if (seconds >= 3600) "${seconds / 3600}:$rest" else rest.removePrefix("0")
    }

    /** Never 100 before the end. */
    fun percent(part: Long, whole: Long): Int = when {
        whole <= 0 -> 0
        part >= whole -> 100
        else -> min(99, (part.toDouble() / whole * 100).toInt())
    }

    private fun oneDecimal(value: Double): String {
        val tenths = Math.round(value * 10)
        return "${tenths / 10}.${tenths % 10}"
    }
}

fun ULong.asLong() = toLong().coerceAtLeast(0)
