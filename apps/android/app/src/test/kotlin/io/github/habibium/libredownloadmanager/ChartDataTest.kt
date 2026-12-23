package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.Connection
import io.github.habibium.libredownloadmanager.engine.Traffic
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZonedDateTime
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ChartDataTest {
    @Test
    fun axesEndAtRoundNumbers() {
        for ((value, top) in listOf(0L to 1L, 7L to 8L, 11L to 20L, 17_100_000L to 20_000_000L, 31_500_000L to 40_000_000L)) {
            assertEquals(top, ChartData.roundTop(value))
        }
        assertTrue(ChartData.roundTop(Long.MAX_VALUE) >= Long.MAX_VALUE / 2)
        assertEquals("nothing still needs a scale", 1000, ChartData.speedTop(0, 0))
    }

    @Test
    fun aDistantLimitDoesNotFlattenTheCurve() {
        assertEquals(3_000_000, ChartData.speedTop(1_000_000, 3_000_000))
        assertTrue(ChartData.showsLimit(1_000_000, 3_000_000))
        assertEquals(1_000_000, ChartData.speedTop(1_000_000, 50_000_000))
        assertFalse(ChartData.showsLimit(1_000_000, 50_000_000))
        assertFalse(ChartData.showsLimit(1_000_000, 0))
    }

    @Test
    fun theCellsCoverTheWholeFile() {
        assertEquals(0L to 25L, ChartData.stretchOf(0, 100, 4))
        assertEquals(75L to 100L, ChartData.stretchOf(3, 100, 4))
        assertEquals(5_000_000_000_000, ChartData.stretchOf(255, 5_000_000_000_000, 256).second)
    }

    @Test
    fun theWindowGrowsWithTheHistory() {
        assertEquals(listOf(60, 60, 120, 300, 300), listOf(0, 60, 61, 121, 400).map(ChartData::window))
    }

    @Test
    fun connectionsFindTheirCell() {
        fun at(position: Long, total: Long) = ChartData.cellOf(Connection(0u, 0u, position.toULong(), 0u, 0u), total, 256)
        assertEquals(0, at(0, 1000))
        assertEquals(128, at(500, 1000))
        assertEquals("the end belongs to the last one", 255, at(1000, 1000))
        assertEquals(153, at(3_000_000_000_000, 5_000_000_000_000))
        assertNull(at(5, 0))
    }

    @Test
    fun labelsOfBarsDoNotTouch() {
        assertEquals(1, ChartData.labelStep(slot = 40f, labelWidth = 30f))
        assertEquals(5, ChartData.labelStep(slot = 10f, labelWidth = 34f))
        assertEquals(7, ChartData.labelStep(slot = 10f, labelWidth = 66f))
    }

    @Test
    fun hoursBecomeDaysOfTheUser() {
        val zone = ZoneId.of("Asia/Dhaka")
        val now = ZonedDateTime.of(2026, 12, 23, 1, 30, 0, 0, zone)
        fun traffic(time: ZonedDateTime, size: Int) = Traffic(time.toEpochSecond().toULong(), size.toULong(), 1u, 1u)
        val days = Day.last(
            31,
            listOf(
                traffic(now.minusDays(40), 999),
                traffic(now.minusDays(30).withHour(0), 1),
                // The same day in Greenwich, but not here.
                traffic(now.withHour(0).minusHours(1), 20),
                traffic(now.withHour(0), 300),
                traffic(now.withHour(1), 4000),
            ),
            now.toInstant(),
            zone,
        )
        assertEquals(31, days.size)
        assertEquals(LocalDate.of(2026, 11, 23), days.first().date)
        assertEquals(listOf(1L, 20L, 4300L), listOf(days.first(), days[29], days.last()).map { it.downloaded })
        assertEquals(4321, Day.sum(days).downloaded)
        assertEquals(4, Day.sum(days).files)
    }

    @Test
    fun aDayWithAnExtraHourIsStillOneDay() {
        val zone = ZoneId.of("Europe/Berlin")
        val now = ZonedDateTime.of(2026, 10, 26, 12, 0, 0, 0, zone)
        val sunday = ZonedDateTime.of(2026, 10, 25, 0, 0, 0, 0, zone)
        val hours = (0L until 25).map { Traffic((sunday.toEpochSecond() + it * 3600).toULong(), 1u, 0u, 0u) }
        assertEquals(listOf(25L, 0L), Day.last(2, hours, now.toInstant(), zone).map { it.downloaded })
    }
}
