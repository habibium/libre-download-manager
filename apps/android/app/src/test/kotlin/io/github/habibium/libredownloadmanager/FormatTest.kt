package io.github.habibium.libredownloadmanager

import org.junit.Assert.assertEquals
import org.junit.Test

/** The same cases as in `ldm-types/src/format.rs`, because both must say the same. */
class FormatTest {
    @Test
    fun sizes() {
        assertEquals("0 B", Format.size(0))
        assertEquals("999 B", Format.size(999))
        assertEquals("1.0 kB", Format.size(1000))
        assertEquals("999.9 kB", Format.size(999_949))
        assertEquals("1.0 MB", Format.size(999_950))
        assertEquals("1.5 GB", Format.size(1_500_000_000))
        assertEquals("5.0 TB", Format.size(5_000_000_000_000))
        assertEquals("0 B", Format.size(ULong.MAX_VALUE))
        assertEquals("20 MB", Format.round(20_000_000))
    }

    @Test
    fun durations() {
        for ((seconds, text) in listOf(
            0L to "0 s",
            59L to "59 s",
            130L to "2 min 10 s",
            300L to "5 min",
            660L to "11 min",
            3_600L to "1 h",
            5_400L to "1 h 30 min",
            100_000L to "1 d 3 h",
            172_800L to "2 d",
        )) assertEquals(text, Format.duration(seconds))
    }

    @Test
    fun nothingIsCompleteBeforeTheEnd() {
        assertEquals(99, Format.percent(9_999, 10_000))
        assertEquals(100, Format.percent(10_000, 10_000))
        assertEquals(0, Format.percent(0, 0))
        assertEquals(0, Format.percent(3_000_000_000, 5_000_000_000_000))
    }
}
