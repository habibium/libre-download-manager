package io.github.habibium.libredownloadmanager

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.MediaEntry
import io.github.habibium.libredownloadmanager.engine.MediaFormat
import io.github.habibium.libredownloadmanager.engine.MediaRequest
import io.github.habibium.libredownloadmanager.engine.MediaSettings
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

class VideosTest {
    private val engine = FakeEngine()

    private fun settings(format: MediaFormat = MediaFormat.BEST, height: Int? = null, vararg subtitles: String) =
        MediaSettings(format, height?.toUInt(), subtitles.toList(), true)

    private suspend fun draft(settings: MediaSettings = settings()) = VideoDraft("https://video.test/1", { engine }, settings).also { it.look() }

    private fun mediaOf(draft: VideoDraft) = draft.items(request).single().request.media
    private val request = AddRequest("")
    private fun wish(format: MediaFormat = MediaFormat.BEST, height: Int? = null, vararg subtitles: String) =
        MediaRequest(format, height?.toUInt(), subtitles.toList(), emptyList())

    private suspend fun form(text: String, fetchesVideos: Boolean = true, look: Look = Look.Nowhere, settings: MediaSettings = settings()): AddForm {
        val offer = Offer(text.lines(), look = look)
        val state = MutableStateFlow(sampleSettings.copy(media = settings))
        val form = AddForm({ engine }, engine::addNew, state, TextFieldState(text), offer) { fetchesVideos }
        form.guess()
        form.read()
        form.video?.look()
        return form
    }

    private suspend fun AddForm.submitFreely() = submit { emptyMap() }

    @Test
    fun choicesBecomeARequest() = runTest {
        val draft = draft()
        val heights = listOf(2160u, 1080u, 480u).map(VideoQuality::Height)
        assertEquals(listOf(VideoQuality.Best) + heights + listOf(VideoQuality.Sound, VideoQuality.Mp3), draft.qualities)
        assertEquals(wish(), mediaOf(draft))
        draft.quality = VideoQuality.Height(1080u)
        draft.playsEverywhere = true
        clip.subtitles.take(2).forEach(draft::toggle)
        assertEquals(wish(MediaFormat.COMPATIBLE, 1080, "bn", "de"), mediaOf(draft))
        draft.quality = VideoQuality.Mp3
        assertEquals("sound has no subtitles", wish(MediaFormat.MP3), mediaOf(draft))
        assertEquals(listOf("2160p60 HDR", "1080p", "480p"), clip.qualities.map { it.name })
    }

    @Test
    fun theSettingsDecideWhatIsChosenFirst() = runTest {
        assertEquals(VideoQuality.Height(1080u), draft(settings(height = 1440)).quality)
        assertEquals(VideoQuality.Height(480u), draft(settings(height = 240)).quality)
        assertEquals(VideoQuality.Best, draft(settings(height = 4320)).quality)
        assertEquals(VideoQuality.Sound, draft(settings(MediaFormat.AUDIO)).quality)
        val draft = draft(settings(MediaFormat.COMPATIBLE, null, "en", "fr"))
        assertTrue(draft.playsEverywhere)
        assertEquals("only what is there", setOf("en-GB"), draft.subtitles)
    }

    @Test
    fun aSiteMayTellLittle() = runTest {
        engine.media = Result.success(clip.copy(qualities = listOf(clip.qualities[0].copy(height = 0u))))
        val unknown = draft(settings(height = 720))
        assertEquals(VideoQuality.Best, unknown.quality)
        assertEquals(listOf(VideoQuality.Best, VideoQuality.Sound, VideoQuality.Mp3), unknown.qualities)
        engine.media = Result.success(clip.copy(qualities = emptyList()))
        assertEquals("only sound", listOf(VideoQuality.Sound, VideoQuality.Mp3), draft().qualities)
        assertEquals(VideoQuality.Sound, draft().quality)
    }

    @Test
    fun aListBecomesSeveralDownloadsInAFolder() = runTest {
        val entries = (1..3).map { MediaEntry("https://video.test/$it", "Part $it", null) }
        engine.media = Result.success(clip.copy(title = "Course", entries = entries, subtitles = emptyList()))
        val form = form("https://video.test/list", settings = settings(height = 720, subtitles = arrayOf("en")))
        assertEquals(AddForm.Place.New("Course"), form.place(sampleSettings))
        assertFalse(form.takesName)
        form.video!!.chosen = emptySet()
        assertFalse(form.canSubmit)
        form.video!!.toggle(2)
        form.video!!.toggle(0)
        assertEquals(2, form.submitFreely()?.added?.size)
        assertEquals(listOf("https://video.test/1", "https://video.test/3"), engine.added.map { it.url })
        assertTrue(engine.added.all { it.folder == "Course" && it.media == wish(height = 720, subtitles = arrayOf("en")) })
    }

    @Test
    fun aSingleVideoIsLookedUpAtOnce() = runTest {
        val form = form("https://video.test/1")
        assertTrue(form.takesName)
        assertFalse(form.isSingleFile || form.hasFiles || form.canLookForVideo)
        form.name.setTextAndPlaceCursorAtEnd("mine")
        form.unpacks = true
        form.submitFreely()
        val added = engine.added.single()
        assertEquals(listOf(clip.url, "mine"), listOf(added.url, added.filename))
        assertNull(added.unpack)
    }

    /** Adds before anybody knows what is there, which comes a moment later. */
    private suspend fun TestScope.addAtOnce(link: String, look: Look = Look.Nowhere): Pair<AddForm, Adder.Outcome?> {
        val state = MutableStateFlow(sampleSettings.copy(media = settings(height = 720)))
        val form = AddForm({ engine }, engine::addNew, state, TextFieldState(link), Offer(listOf(link), look = look)) { true }
        form.guess()
        form.read()
        var outcome: Adder.Outcome? = null
        val adding = launch { outcome = form.submitFreely() }
        runCurrent()
        assertTrue("it waits", adding.isActive && engine.added.isEmpty())
        form.video!!.look()
        adding.join()
        return form to outcome
    }

    @Test
    fun whoeverIsQuickGetsTheUsualQuality() = runTest {
        assertEquals(1, addAtOnce("https://video.test/1").second?.added?.size)
        assertEquals(wish(height = 480), engine.added.single().media)
    }

    @Test
    fun whoeverIsQuickIsAskedAgainIfThereAreSeveral() = runTest {
        engine.media = Result.success(clip.copy(title = "Course", entries = listOf(MediaEntry("https://video.test/1", "One", null))))
        val (form, outcome) = addAtOnce("https://video.test/list")
        assertNull(outcome)
        assertTrue(engine.added.isEmpty())
        assertEquals("now that they are seen", 1, form.submitFreely()?.added?.size)
    }

    @Test
    fun whoeverIsQuickDoesNotGetThePageInstead() = runTest {
        engine.media = Result.failure(EngineException.NoMedia("there is no video on this page"))
        assertNull(addAtOnce("https://a.test/page", Look.OnPages).second)
        assertTrue(engine.added.isEmpty())
    }

    @Test
    fun severalVideosComeAsTheSettingsSay() = runTest {
        val form = form("https://video.test/1\nhttps://video.test/2\nhttps://a.test/x.zip", settings = settings(height = 720))
        assertNull(form.video)
        assertEquals(2, form.videoCount)
        assertTrue(form.hasFiles)
        form.submitFreely()
        assertEquals(listOf(720u, 720u, null), engine.added.map { it.media?.maxHeight })
        assertEquals(0, engine.looks)
    }

    @Test
    fun aPageIsLookedAtOnlyWhenAsked() = runTest {
        engine.media = Result.failure(EngineException.NoMedia("there is no video on this page"))
        val typed = form("https://a.test/page")
        assertTrue(typed.canLookForVideo)
        assertNull(typed.video)
        typed.lookForVideo()
        typed.video!!.look()
        assertFalse(typed.canLookForVideo)
        typed.submitFreely()
        assertNull("the page itself can still be saved", engine.added.single().media)
        assertTrue("shared pages are looked at", form("https://a.test/page", look = Look.OnPages).video!!.hasNone)
    }

    @Test
    fun aSharedFileIsNoPage() = runTest {
        val shared = form("https://a.test/x.zip", look = Look.OnPages)
        assertNull(shared.video)
        assertTrue(shared.canSubmit)
        assertEquals("asked for by hand", clip, form("https://a.test/x.zip", look = Look.Everywhere).video?.preview)
    }

    @Test
    fun whereAPageHasAVideoItIsAdded() = runTest {
        val form = form("https://a.test/page", look = Look.OnPages)
        form.submitFreely()
        assertEquals(wish(), engine.added.single().media)
        assertEquals(clip.url, engine.added.single().url)
    }

    @Test
    fun anotherLinkForgetsTheVideo() = runTest {
        val form = form("https://video.test/1")
        form.text.setTextAndPlaceCursorAtEnd("https://a.test/x.zip")
        form.guess()
        assertNull(form.video)
        form.read()
        assertTrue(form.isSingleFile)
    }

    @Test
    fun withoutProgramsAPageIsAPage() = runTest {
        val form = form("https://video.test/1", fetchesVideos = false, look = Look.OnPages)
        assertNull(form.video)
        assertTrue(form.isSingleFile)
        form.submitFreely()
        assertNull(engine.added.single().media)
    }

    @Test
    fun settingsKeepTheirParts() {
        val start = settings(MediaFormat.COMPATIBLE, 900, "en")
        assertEquals(VideoQuality.Height(900u), start.quality)
        assertTrue(VideoQuality.Height(900u) in start.qualities)
        assertEquals(settings(MediaFormat.COMPATIBLE, null, "en"), start.with(VideoQuality.Best))
        assertEquals(settings(MediaFormat.MP3, null, "en"), start.with(VideoQuality.Mp3))
        assertEquals(settings(MediaFormat.BEST, 900, "en"), start.with(start.quality, playsEverywhere = false))
    }

    @Test
    fun lengthsLookAsInPlayers() {
        assertEquals(listOf("0:07", "10:35", "1:02:05"), listOf(7L, 635, 3725).map(Format::playingTime))
    }
}
