package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.PageLinks
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PageFormTest {
    private val engine = FakeEngine(refused = setOf("https://a.test/2.zip", "https://gone.test"))
    private val videos = sampleSettings.media.request()
    private val form = PageForm({ engine }, engine::addNew, sampleSettings.categories, videos)

    init {
        engine.page = PageLinks(
            "Scans",
            listOf(
                linkTo("https://a.test/about", "About"),
                linkTo("https://a.test/1.zip", "The first"),
                linkTo("https://a.test/2.zip", "The second"),
                linkTo("https://a.test/film.mp4"),
                linkTo("magnet:?xt=urn:btih:abc&dn=All"),
                linkTo("https://video.test/watch"),
            ),
        )
    }

    private fun shown() = form.visible.map { it.link.title }

    @Test
    fun offersWhatThePageHas() = runTest {
        form.look(" a.test ")
        assertEquals(PageForm.Progress.Ready, form.progress)
        assertEquals("Scans", form.title)
        assertEquals(listOf(5, 1, 2, 1, 1, 1), form.filters.map { it.second })
        assertEquals(listOf("1.zip", "2.zip", "film.mp4", "All", "https://video.test/watch"), shown())
        form.search = "FIRST"
        assertEquals(listOf("1.zip"), shown())
        form.chooseVisible(true)
        assertTrue(form.areAllVisibleChosen)
        form.search = ""
        assertFalse(form.areAllVisibleChosen)
        assertTrue("a search leaves the others alone", form.isAnyVisibleChosen)
        form.chooseVisible(false)
        assertTrue(form.chosen.isEmpty())
    }

    @Test
    fun whatFailedStaysChosen() = runTest {
        form.look("https://a.test/scans")
        form.filter = form.filters.first { (it.first as? PageForm.Filter.Of)?.category?.id == "archive" }.first
        form.chooseVisible(true)
        form.toggle(4)
        val outcome = form.submit(" My scans ")
        assertEquals(1, outcome.failures.size)
        assertEquals(setOf(2), form.chosen)
        val (zip, magnet) = engine.added
        assertEquals("My scans", zip.folder)
        assertEquals("https://a.test/scans", zip.referrer)
        assertNull("other users need not know the page", magnet.referrer)
    }

    @Test
    fun pagesWithVideosNeedThePrograms() = runTest {
        form.look("a.test")
        form.toggle(5)
        form.submit("")
        assertEquals(videos, engine.added.single().media)
        val without = PageForm({ engine }, engine::addNew, sampleSettings.categories)
        without.look("a.test")
        assertFalse(without.filters.any { it.first == PageForm.Filter.Videos })
        without.toggle(5)
        without.submit("")
        assertNull(engine.added.last().media)
    }

    @Test
    fun problemsAreExplained() = runTest {
        form.look("gone.test")
        assertEquals(PageForm.Progress.Failed("The server answered 404 Not Found"), form.progress)
        engine.page = PageLinks("", emptyList())
        form.look("a.test")
        assertEquals(PageForm.Progress.Nothing, form.progress)
    }

    @Test
    fun aPageWithNothingButPagesShowsThem() = runTest {
        engine.page = PageLinks("", listOf(linkTo("https://a.test/about", "About")))
        form.look("a.test")
        assertEquals(PageForm.Filter.Pages, form.filter)
        assertEquals(listOf("About"), shown())
    }
}
