package io.github.habibium.libredownloadmanager

import android.content.Context
import android.text.format.DateFormat
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/** Points in time as the user is used to them, but in the language of the app. */
object Moments {
    private val locale: Locale get() = Locale.getDefault().takeIf { it.language == "en" } ?: Locale.UK

    fun of(context: Context, unixSeconds: Long): String {
        val time = Instant.ofEpochSecond(unixSeconds).atZone(ZoneId.systemDefault())
        return DateTimeFormatter.ofPattern(pattern(if (DateFormat.is24HourFormat(context)) "dMMMyyyyHm" else "dMMMyyyyhm"), locale).format(time)
    }

    /** "Wed, 25 Nov" */
    fun day(date: LocalDate): String = DateTimeFormatter.ofPattern(pattern("EEEdMMM"), locale).format(date)

    /** "25 Nov" */
    fun shortDay(date: LocalDate): String = DateTimeFormatter.ofPattern(pattern("dMMM"), locale).format(date)

    private fun pattern(skeleton: String) = DateFormat.getBestDateTimePattern(locale, skeleton)
}
