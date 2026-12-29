package io.github.habibium.libredownloadmanager

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import io.github.habibium.libredownloadmanager.engine.LinkKind
import io.github.habibium.libredownloadmanager.engine.Settings
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AddFormTest {
    private fun form(text: String, engine: FakeEngine = FakeEngine(), settings: Settings = sampleSettings) =
        AddForm({ engine }, engine::addNew, MutableStateFlow(settings), TextFieldState(text)).also { it.guess() }

    private suspend fun AddForm.submitFreely() = submit { emptyMap() }

    @Test
    fun aPatternStandsForMany() = runTest {
        val engine = FakeEngine()
        val form = form("https://a.test/part[1-4].zip", engine)
        assertEquals("a guess", 1, form.links.size)
        form.read()
        assertEquals(4, form.links.size)
        assertFalse(form.isSingleFile)
        form.submitFreely()
        assertEquals((1..4).map { "https://a.test/part$it.zip" }, engine.added.map { it.url })
    }

    @Test
    fun aQuickTapWaitsForTheEngine() = runTest {
        val engine = FakeEngine()
        val form = form("https://a.test/part[1-3].zip", engine)
        assertFalse(form.isRead)
        assertEquals(3, form.submitFreely()?.added?.size)
    }

    @Test
    fun linesWithoutALinkAreCounted() = runTest {
        val form = form("Look here\nhttps://a.test/a.zip")
        form.read()
        assertEquals(1, form.unreadableLines)
        assertEquals(listOf("https://a.test/a.zip"), form.links.map { it.url })
    }

    @Test
    fun whatNobodyUnderstandsGoesToTheEngine() = runTest {
        val engine = FakeEngine(refused = setOf("nonsense"))
        val form = form("nonsense", engine)
        form.read()
        assertEquals(0, form.unreadableLines)
        val outcome = form.submitFreely()
        assertEquals("Not this one", outcome?.failures?.single()?.reason)
        assertEquals("nonsense", form.text.text.toString())
    }

    @Test
    fun onlyASingleFileHasANameAndAChecksum() = runTest {
        val engine = FakeEngine()
        val form = form("https://a.test/a.zip\nhttps://a.test/b.zip", engine)
        form.read()
        form.name.setTextAndPlaceCursorAtEnd("mine.zip")
        form.checksum.setTextAndPlaceCursorAtEnd("nonsense")
        assertTrue("the checksum does not count", form.canSubmit)
        form.submitFreely()
        assertTrue(engine.added.all { it.filename == null && it.checksum == null })

        val single = form("https://a.test/a.zip", engine)
        single.read()
        single.checksum.setTextAndPlaceCursorAtEnd("nonsense")
        assertFalse(single.canSubmit)
        single.checksum.setTextAndPlaceCursorAtEnd("")
        single.name.setTextAndPlaceCursorAtEnd(" mine.zip ")
        single.submitFreely()
        assertEquals("mine.zip", engine.added.last().filename)
    }

    @Test
    fun whatFailedStays() = runTest {
        val engine = FakeEngine(refused = setOf("https://a.test/2.zip"))
        val form = form("https://a.test/[1-3].zip", engine)
        val outcome = form.submitFreely()!!
        assertEquals(3, outcome.total)
        assertEquals(2, outcome.added.size)
        assertEquals("https://a.test/2.zip", form.text.text.toString())
        assertEquals(1, form.links.size)
    }

    @Test
    fun linksOutOfReachAreNotTried() = runTest {
        val engine = FakeEngine()
        val form = form("http://10.0.0.2/a.zip\nhttps://a.test/b.zip", engine)
        val outcome = form.submit { mapOf("http://10.0.0.2/a.zip" to "not allowed") }!!
        assertEquals(listOf("https://a.test/b.zip"), engine.added.map { it.url })
        assertEquals("not allowed", outcome.failures.single().reason)
        assertNull("the user has thought better of it", form.submit { null })
    }

    private fun TestScope.answer(form: AddForm, again: Boolean): String {
        runCurrent()
        val question = form.adder.question!!
        question.answer(again)
        return "${question.first} ${question.count}/${question.total}"
    }

    @Test
    fun whatIsThereAlreadyIsAskedAbout() = runTest {
        for (again in listOf(true, false)) {
            val engine = FakeEngine(known = setOf("https://a.test/a.zip"))
            val form = form("https://a.test/a.zip\nhttps://a.test/b.zip", engine)
            form.read()
            var outcome: Adder.Outcome? = null
            launch { outcome = form.submitFreely() }
            assertEquals("a.zip 1/2", answer(form, again))
            runCurrent()
            assertNull(form.adder.question)
            assertEquals(if (again) 2 else 1, engine.added.size)
            assertTrue(outcome!!.failures.isEmpty())
            assertEquals(if (again) null else 7uL, outcome?.known)
        }
    }

    @Test
    fun plansCountOnlyIfTheyAreStillToCome() = runTest {
        val engine = FakeEngine()
        val form = form("https://a.test/a.zip", engine)
        form.startsLater = true
        form.startsPaused = true
        form.startAt = 4_000_000_000u
        form.submitFreely()
        assertEquals(4_000_000_000uL, engine.added.last().startAt)
        assertFalse("it would never start", engine.added.last().startPaused)
        form.startAt = 1u
        form.submitFreely()
        assertNull(engine.added.last().startAt)
        form.startsLater = false
        form.submitFreely()
        assertTrue(engine.added.last().startPaused)
    }

    @Test
    fun outsideOfTheHoursItMayStartAllTheSame() = runTest {
        val engine = FakeEngine()
        val form = form("https://a.test/a.zip", engine)
        form.startsAnyway = true
        val outcome = form.submitFreely()!!
        assertEquals(outcome.added, engine.resumed)
        form.startsPaused = true
        form.submitFreely()
        assertEquals("paused stays paused", 1, engine.resumed.size)
    }

    @Test
    fun onlyWhatDiffersFromTheSettingsIsSent() = runTest {
        val engine = FakeEngine()
        val form = form("https://a.test/a.zip", engine)
        form.unpacks = false
        form.submitFreely()
        assertNull(engine.added.last().unpack)
        form.unpacks = true
        form.submitFreely()
        assertEquals(true, engine.added.last().unpack)
        assertNull(engine.added.last().directory)
    }

    @Test
    fun namesTheFolderOfTheCategory() = runTest {
        val sorting = sampleSettings.copy(sortIntoFolders = true)
        val form = form("https://a.test/a.zip", settings = sorting)
        form.read()
        assertEquals(AddForm.Place.Of("Archives"), form.place(sorting))
        assertNull(form.place(sampleSettings))
        form.text.setTextAndPlaceCursorAtEnd("https://a.test/a.zip\nhttps://a.test/b.mp4")
        form.guess()
        form.read()
        assertEquals(AddForm.Place.ByCategory, form.place(sorting))
        form.directory = "/storage/emulated/0/Documents"
        assertNull(form.place(sorting))
    }

    @Test
    fun aSlowAnswerToAnOldTextIsIgnored() = runTest {
        val form = form("https://a.test/a.zip")
        val reading = launch { form.read() }
        form.text.setTextAndPlaceCursorAtEnd("magnet:?xt=urn:btih:abc")
        form.guess()
        reading.join()
        assertEquals(LinkKind.TORRENT, form.links.single().kind)
    }
}
