package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.EngineStatus
import io.github.habibium.libredownloadmanager.engine.ProxyMode
import io.github.habibium.libredownloadmanager.engine.ProxySettings
import io.github.habibium.libredownloadmanager.engine.TimeWindow
import java.time.DayOfWeek
import java.time.ZonedDateTime
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PlansTest {
    @Test
    fun suggestsTheNextNight() {
        fun at(text: String) = ZonedDateTime.parse(text)
        assertEquals(at("2026-12-29T01:00+01:00[Europe/Berlin]"), Plans.suggestion(at("2026-12-28T20:15+01:00[Europe/Berlin]")))
        assertEquals(at("2026-12-28T01:00+01:00[Europe/Berlin]"), Plans.suggestion(at("2026-12-28T00:15+01:00[Europe/Berlin]")))
    }

    @Test
    fun theLaterOfTwoReasonsCounts() {
        val planned = download(1, state = DownloadState.QUEUED).copy(startAt = 500u)
        assertEquals(500uL, Plans.startOf(planned, freeStatus, now = 100u))
        assertEquals(900uL, Plans.startOf(planned, EngineStatus(900u, false), now = 100u))
        assertNull(Plans.startOf(planned, freeStatus, now = 500u))
        assertNull(Plans.startOf(planned.copy(state = DownloadState.PAUSED), freeStatus, now = 100u))
    }

    @Test
    fun bannersTellOnlyWhatMatters() {
        val closed = EngineStatus(900u, isSlow = true)
        val settings = sampleSettings.copy(slowNow = true)
        assertEquals(listOf(PlanBanner.Waiting(900u)), PlanBanner.of(closed, settings, waits = true, runs = false))
        assertEquals(listOf(PlanBanner.Slow(1_000_000u, true)), PlanBanner.of(closed, settings, waits = false, runs = true))
        assertTrue(PlanBanner.of(closed, settings, waits = false, runs = false).isEmpty())
        assertEquals(listOf(PlanBanner.Slow(1_000_000u, false)), PlanBanner.of(closed, sampleSettings, waits = false, runs = true))
    }

    @Test
    fun aWindowKeepsItsLastDay() {
        var window = TimeWindow(true, 0b0000001u, 60u, 60u)
        assertTrue(DayOfWeek.MONDAY in window)
        assertFalse(DayOfWeek.SUNDAY in window)
        assertEquals(window, window.toggle(DayOfWeek.MONDAY))
        window = window.toggle(DayOfWeek.SUNDAY).toggle(DayOfWeek.MONDAY)
        assertEquals(0b1000000.toUByte(), window.days)
        assertEquals(R.string.whole_day, window.hint)
        assertEquals(R.string.ends_next_day, window.copy(from = 1380u).hint)
        assertNull(window.copy(to = 1380u).hint)
    }

    @Test
    fun proxiesComeApartAndTogether() {
        val saved = ProxySettings(ProxyMode.MANUAL, "socks5://anna:p%40ss%2Fword@proxy.test:1080", listOf("<local>", "example.org", "10.0.0.0/8"))
        val fields = ProxyFields.of(saved)
        assertEquals("socks5://proxy.test:1080", fields.address)
        assertEquals(listOf("anna", "p@ss/word"), listOf(fields.username, fields.password))
        assertEquals("example.org, 10.0.0.0/8", fields.bypass)
        assertTrue(fields.skipsLocalNetwork)
        assertEquals(saved, fields.settings())
        assertEquals("http://proxy.test:3128", fields.copy(address = "proxy.test:3128", username = "").settings()?.url)
        assertEquals(ProxyFields("", "", "", "", false), ProxyFields.of(ProxySettings(ProxyMode.SYSTEM, "", emptyList())))
        for (wrong in listOf("", "ftp://proxy.test", "http://", "a b", "http://x@proxy.test", "http://a:1b", "http://a:1/x")) {
            assertNull(wrong, fields.copy(address = wrong).settings())
        }
    }

    @Test
    fun categoriesAreTidied() {
        val typed = CategoryFields("own-1", " Books: old ", "", ".PDF, *.epub  pdf\nmobi")
        val category = typed.category()!!
        assertEquals("Books: old", category.name)
        assertEquals("Books- old", category.folder)
        assertEquals(listOf("pdf", "epub", "mobi"), category.extensions)
        assertEquals("a/b", typed.copy(folder = "a / b").category()?.folder)
        for (wrong in listOf(typed.copy(name = " "), typed.copy(extensions = " ., "), typed.copy(folder = "../up"))) assertNull(wrong.category())
        assertEquals(CategoryFields("own-1", "Books: old", "Books- old", "pdf epub mobi"), CategoryFields(category))
    }
}
