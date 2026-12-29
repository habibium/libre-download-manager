package io.github.habibium.libredownloadmanager

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.EngineInterface
import io.github.habibium.libredownloadmanager.engine.MediaFormat
import io.github.habibium.libredownloadmanager.engine.MediaPreview
import io.github.habibium.libredownloadmanager.engine.MediaQuality
import io.github.habibium.libredownloadmanager.engine.MediaRequest
import io.github.habibium.libredownloadmanager.engine.MediaSettings
import io.github.habibium.libredownloadmanager.engine.Subtitle
import kotlinx.coroutines.CompletableDeferred

/** One choice for picture and sound. The format for old devices is a switch of its own. */
sealed interface VideoQuality {
    data object Best : VideoQuality

    /** The best that has no more [lines]. */
    data class Height(val lines: UInt) : VideoQuality
    data object Sound : VideoQuality
    data object Mp3 : VideoQuality

    val hasPicture get() = this is Best || this is Height

    fun request(playsEverywhere: Boolean, subtitles: List<String>) = MediaRequest(
        format = when {
            this == Sound -> MediaFormat.AUDIO
            this == Mp3 -> MediaFormat.MP3
            playsEverywhere -> MediaFormat.COMPATIBLE
            else -> MediaFormat.BEST
        },
        maxHeight = (this as? Height)?.lines,
        subtitles = if (hasPicture) subtitles else emptyList(),
        cookies = emptyList(),
    )
}

val MediaSettings.playsEverywhere get() = format == MediaFormat.COMPATIBLE

val MediaSettings.quality: VideoQuality
    get() {
        val height = maxHeight
        return when {
            format == MediaFormat.AUDIO -> VideoQuality.Sound
            format == MediaFormat.MP3 -> VideoQuality.Mp3
            height != null -> VideoQuality.Height(height)
            else -> VideoQuality.Best
        }
    }

fun MediaSettings.with(quality: VideoQuality, playsEverywhere: Boolean = this.playsEverywhere): MediaSettings =
    quality.request(playsEverywhere, subtitles).let { copy(format = it.format, maxHeight = it.maxHeight) }

fun MediaSettings.request() = quality.request(playsEverywhere, subtitles)

/** For choices that are made before anybody has asked the site. One that was set elsewhere is among them. */
val MediaSettings.qualities: List<VideoQuality>
    get() = listOf(VideoQuality.Best) +
        (listOf(2160u, 1440u, 1080u, 720u, 480u, 360u) + listOfNotNull(maxHeight)).distinct().sortedDescending().map(VideoQuality::Height) +
        listOf(VideoQuality.Sound, VideoQuality.Mp3)

/** "2160p60 HDR" */
val MediaQuality.name get() = "${height}p" + (if (fps > 30u) "$fps" else "") + if (isHdr) " HDR" else ""

val Subtitle.title get() = name.ifEmpty { language }

/** A video or a list of videos in the form, with what can be chosen about it. */
@Stable
class VideoDraft(val link: String, private val engine: suspend () -> EngineInterface, private val settings: MediaSettings) {
    sealed interface Progress {
        data object Looking : Progress
        data class Failed(val error: EngineException) : Progress
        data class Ready(val preview: MediaPreview) : Progress
    }

    var progress by mutableStateOf<Progress>(Progress.Looking)
        private set
    val preview get() = (progress as? Progress.Ready)?.preview

    /** Grows with every wish to look again. */
    var attempt by mutableIntStateOf(0)
        private set
    var quality by mutableStateOf(settings.quality)
    var playsEverywhere by mutableStateOf(settings.playsEverywhere)

    /** Languages. */
    var subtitles by mutableStateOf(emptySet<String>())
        private set

    /** Of a list, by index. */
    var chosen by mutableStateOf(emptySet<Int>())

    private var answered = CompletableDeferred<Unit>()

    /** Returns once it is known what there is. */
    suspend fun settled() = answered.await()

    /** Takes several seconds, and ends when it is cancelled. */
    suspend fun look() {
        if (answered.isCompleted) answered = CompletableDeferred()
        progress = Progress.Looking
        progress = try {
            engine().inspectMedia(link, emptyList()).let { found ->
                quality = start(found)
                subtitles = settings.subtitles.mapNotNullTo(LinkedHashSet()) { match(it, found.subtitles) }
                chosen = found.entries.indices.toSet()
                Progress.Ready(found)
            }
        } catch (error: EngineException) {
            Progress.Failed(error)
        }
        answered.complete(Unit)
    }

    fun lookAgain() {
        attempt++
    }

    /** The choice that comes closest to the settings. */
    private fun start(found: MediaPreview): VideoQuality {
        val wanted = settings.quality
        val heights = heightsOf(found)
        return when {
            found.entries.isNotEmpty() || !wanted.hasPicture -> wanted
            found.qualities.isEmpty() -> VideoQuality.Sound
            heights.isEmpty() || wanted !is VideoQuality.Height || wanted.lines >= heights.first() -> VideoQuality.Best
            else -> VideoQuality.Height(heights.firstOrNull { it <= wanted.lines } ?: heights.last())
        }
    }

    /** "en" also finds "en-GB". */
    private fun match(language: String, among: List<Subtitle>) =
        (among.find { it.language == language } ?: among.find { it.language.startsWith("$language-") })?.language

    /** Those that the site tells. */
    private fun heightsOf(found: MediaPreview) = found.qualities.map { it.height }.filter { it > 0u }

    // Choices

    val isList get() = preview?.entries?.isNotEmpty() == true
    val hasNone get() = (progress as? Progress.Failed)?.error is EngineException.NoMedia

    val qualities: List<VideoQuality>
        get() {
            val found = preview?.takeIf { it.entries.isEmpty() } ?: return settings.qualities
            val pictures = if (found.qualities.isEmpty()) emptyList() else listOf(VideoQuality.Best) + heightsOf(found).map(VideoQuality::Height)
            return pictures + listOf(VideoQuality.Sound, VideoQuality.Mp3)
        }

    fun toggle(subtitle: Subtitle) {
        subtitles = if (subtitle.language in subtitles) subtitles - subtitle.language else subtitles + subtitle.language
    }

    fun toggle(entry: Int) {
        chosen = if (entry in chosen) chosen - entry else chosen + entry
    }

    // Adding

    /** Not with a list from which nothing was chosen. */
    val canBeAdded get() = !isList || chosen.isNotEmpty()

    fun items(options: AddRequest): List<Adder.Item> {
        val found = preview
        // Nobody knows which subtitles the videos of a list have.
        val wanted = if (isList && found?.subtitles.isNullOrEmpty()) settings.subtitles else subtitles.toList()
        val request = options.copy(media = quality.request(playsEverywhere, wanted))
        if (found == null) return listOf(Adder.Item(Links.withoutPassword(link), request.copy(url = link)))
        if (!isList) return listOf(Adder.Item(found.title.ifEmpty { link }, request.copy(url = found.url)))
        return chosen.sorted().map { index ->
            val entry = found.entries[index]
            Adder.Item(entry.title, request.copy(url = entry.url, filename = null, folder = found.title.ifEmpty { null }))
        }
    }
}
