package io.github.habibium.libredownloadmanager

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.EngineInterface
import io.github.habibium.libredownloadmanager.engine.Link
import io.github.habibium.libredownloadmanager.engine.LinkKind
import io.github.habibium.libredownloadmanager.engine.Priority
import io.github.habibium.libredownloadmanager.engine.Settings
import io.github.habibium.libredownloadmanager.engine.TorrentPreview
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext

/** Where to look for a video without being asked again, apart from sites that are known for them. */
enum class Look { Nowhere, OnPages, Everywhere }

/** What another app or part of this one has handed over, or nothing. */
class Offer(
    val links: List<String> = emptyList(),
    val torrents: List<TorrentSource.File> = emptyList(),
    val look: Look = Look.Nowhere,
) {
    val isEmpty get() = links.isEmpty() && torrents.isEmpty()

    operator fun plus(other: Offer) = Offer((links + other.links).distinct(), torrents + other.torrents, maxOf(look, other.look))
}

/** A torrent in the form, and what is known about it. */
@Stable
class TorrentEntry(val source: TorrentSource) {
    var preview by mutableStateOf<TorrentPreview?>(null)
        private set
    var problem by mutableStateOf<String?>(null)
        private set

    /** Null means all files. */
    var chosen by mutableStateOf<Set<UInt>?>(null)

    val size: Long
        get() = preview?.let { known -> known.files.sumOf { if (chosen?.contains(it.index) != false) it.size.asLong() else 0 } } ?: 0

    /** For the engine. */
    val files: List<UInt>? get() = chosen?.sorted()

    suspend fun inspect(engine: suspend () -> EngineInterface) {
        if (preview != null) return
        problem = null
        try {
            preview = engine().inspect(source)
        } catch (error: EngineException) {
            problem = error.reason
        }
    }
}

/** What the form for new downloads holds, and what becomes of it. */
@Stable
class AddForm(
    private val engine: suspend () -> EngineInterface,
    add: suspend (AddRequest) -> ULong,
    private val settings: StateFlow<Settings?>,
    val text: TextFieldState,
    private val offer: Offer = Offer(),
    /** Without the programs for that, a page with a video is a page like all others. Known once the engine is open. */
    private val fetchesVideos: () -> Boolean = { false },
) {
    val adder = Adder(add)

    /** What the text stands for, at first only guessed line by line. A pattern makes many of one line. */
    var links by mutableStateOf(emptyList<Link>())
        private set

    /** The engine has read the text as it is now. */
    var isRead by mutableStateOf(true)
        private set

    /** Lines without a link, next to others that have one. */
    var unreadableLines by mutableIntStateOf(0)
        private set

    val torrentFiles = mutableStateListOf<TorrentEntry>().apply { addAll(offer.torrents.map(::TorrentEntry)) }
    private val linkedTorrents = mutableStateMapOf<String, TorrentEntry>()

    /** Of a single link. */
    var video by mutableStateOf<VideoDraft?>(null)
        private set

    /** The user has pressed the button for it. */
    private val searched = mutableSetOf<String>()

    private fun mayHaveVideo(link: Link) = link.kind == LinkKind.MEDIA || link.url in searched || link.url in offer.links &&
        (offer.look == Look.Everywhere || offer.look == Look.OnPages && link.kind == LinkKind.PAGE)

    /** Null leaves the choice to the settings. */
    var directory by mutableStateOf<String?>(null)
    var priority by mutableStateOf(Priority.NORMAL)
    var connections by mutableStateOf<Int?>(null)
    var isLimited by mutableStateOf(false)
    val limit = TextFieldState(SpeedLimit.format(SpeedLimit.DEFAULT))
    var startsPaused by mutableStateOf(false)
    var startsLater by mutableStateOf(false)

    /** Unix seconds, if [startsLater]. */
    var startAt by mutableStateOf<ULong?>(null)

    /** Outside of the hours for downloads. */
    var startsAnyway by mutableStateOf(false)
    var unpacks by mutableStateOf<Boolean?>(null)

    // These fit only a single file.
    val name = TextFieldState()
    val checksum = TextFieldState()
    val mirrors = TextFieldState()

    // What there is to add

    private val lines get() = Links.lines(text.text.toString())
    val count get() = links.size + torrentFiles.size

    private val single get() = links.singleOrNull().takeIf { count == 1 }

    private fun isVideo(link: Link): Boolean {
        val draft = video?.takeIf { it.link == link.url } ?: return fetchesVideos() && link.kind == LinkKind.MEDIA
        return draft.preview != null || link.kind == LinkKind.MEDIA && !draft.hasNone
    }

    /** Has a checksum and mirrors. */
    val isSingleFile get() = single?.let { it.kind != LinkKind.TORRENT && !isVideo(it) } == true
    val takesName get() = isSingleFile || single?.let(::isVideo) == true && video?.isList != true

    /** Something that is loaded in parts and may be an archive. */
    val hasFiles get() = links.any { it.kind != LinkKind.TORRENT && !isVideo(it) }
    val videoCount get() = links.count(::isVideo)
    val torrentLinks: List<Link> get() = links.filter { it.kind == LinkKind.TORRENT }

    /** What the torrents need, as far as that is known. */
    val torrentSize get() = torrentFiles.sumOf { it.size } + links.sumOf { linkedTorrents[it.url]?.size ?: 0 }

    fun torrentOf(link: Link) = linkedTorrents.getOrPut(link.url) { TorrentEntry(TorrentSource.Link(link.url)) }

    private val otherAddresses get() = Links.lines(mirrors.text.toString())
    private val sum get() = checksum.text.trim().toString()
    val isChecksumValid get() = sum.isEmpty() || Checksum.parse(sum) != null
    val areMirrorsValid get() = otherAddresses.all(Links::isWebLink)
    private val speedLimit get() = if (isLimited) SpeedLimit.parse(limit.text.toString()) else 0uL

    val canSubmit
        get() = count > 0 && speedLimit != null && (!isSingleFile || isChecksumValid && areMirrorsValid) &&
            video?.canBeAdded != false

    /** Where the settings put it, which the folder alone does not say. */
    sealed interface Place {
        data class Of(val folder: String) : Place

        /** For all videos of a list. */
        data class New(val folder: String) : Place
        data object ByCategory : Place
    }

    fun place(settings: Settings): Place? {
        video?.takeIf { it.isList }?.preview?.title?.ifEmpty { null }?.let { return Place.New(it) }
        if (directory != null || !settings.sortIntoFolders) return null
        val category = when {
            single?.let(::isVideo) != true -> single?.category
            video?.quality?.hasPicture != false -> "video"
            else -> "music"
        }
        val folder = settings.categories.find { it.id == category }?.folder
        return if (folder.isNullOrEmpty()) Place.ByCategory else Place.Of(folder)
    }

    // Reading the text

    /** So that nothing waits for the engine. */
    fun guess() {
        val known = links.associateBy { it.url }
        links = lines.map { known[it] ?: Links.guess(it) }
        isRead = links.isEmpty()
        unreadableLines = 0
        if (video?.link != single?.url) video = null
    }

    suspend fun read() {
        val text = text.text.toString()
        val answer = withContext(Dispatchers.Default) {
            try {
                engine().readLinks(text)
            } catch (_: EngineException) {
                emptyList()
            }
        }
        if (text != this.text.text.toString()) return
        // What nobody understands goes to the engine as it is, because it explains what is wrong.
        links = answer.ifEmpty { lines.map(Links::guess) }
        unreadableLines = if (answer.isEmpty()) 0 else lines.count { line -> Links.find(line).isEmpty() }
        isRead = true
        if (video?.link != single?.url) video = null
        single?.takeIf(::mayHaveVideo)?.let(::lookAt)
    }

    // Videos

    /** A single web page may hold one, but nobody looks without being asked. */
    val canLookForVideo get() = fetchesVideos() && isRead && video == null && single?.kind == LinkKind.PAGE

    fun lookForVideo() {
        single?.let {
            searched += it.url
            lookAt(it)
        }
    }

    private fun lookAt(link: Link) {
        if (!fetchesVideos() || video?.link == link.url) return
        video = VideoDraft(link.url, engine, settings.value?.media ?: return)
    }

    // Adding

    private fun options() = AddRequest(
        url = "",
        directory = directory,
        connections = connections?.toUInt(),
        speedLimit = speedLimit ?: 0uL,
        startPaused = startsPaused && !startsLater,
        priority = priority,
        startAt = startAt?.takeIf { startsLater && it > now() },
        unpack = unpacks?.takeIf { it != settings.value?.unpack },
    )

    private fun items(): List<Adder.Item> {
        val options = options()
        val name = name.text.trim().toString().ifEmpty { null }
        val ofLinks = links.flatMap { link ->
            val draft = video?.takeIf { it.link == link.url && isVideo(link) }
            if (draft != null) return@flatMap draft.items(options.copy(unpack = null, filename = name.takeIf { takesName }))
            val request = when {
                link.kind == LinkKind.TORRENT -> options.copy(url = link.url, files = linkedTorrents[link.url]?.files)
                isVideo(link) -> options.copy(url = link.url, unpack = null, media = settings.value?.media?.request())
                isSingleFile -> options.copy(
                    url = link.url,
                    filename = name,
                    checksum = Checksum.parse(sum),
                    mirrors = otherAddresses,
                )
                else -> options.copy(url = link.url)
            }
            listOf(Adder.Item(link.title, request))
        }
        return ofLinks + torrentFiles.mapNotNull { entry ->
            val source = entry.source as? TorrentSource.File ?: return@mapNotNull null
            Adder.Item(source.name, options.copy(torrent = source.base64, files = entry.files))
        }
    }

    /**
     * What failed stays in the form. [blocked] tells which links the system keeps out of reach and why, or null if the
     * user has thought better of it. Null as well if there is something to choose that nobody could know of before.
     */
    suspend fun submit(blocked: suspend (List<String>) -> Map<String, String>?): Adder.Outcome? {
        if (!isRead) read()
        video?.takeIf { it.progress == VideoDraft.Progress.Looking }?.let { draft ->
            draft.settled()
            if (draft.preview == null || draft.isList) return null
        }
        val items = items()
        val outOfReach = blocked(links.map { it.url }) ?: return null
        val (stuck, free) = items.partition { it.request.url in outOfReach }
        val outcome = adder.add(free)
        if (startsAnyway && !startsPaused && !startsLater) for (id in outcome.added) start(id)
        val failures = stuck.map { Adder.Failure(it, outOfReach.getValue(it.request.url)) } + outcome.failures
        if (failures.isNotEmpty()) {
            val failed = failures.mapTo(HashSet()) { it.item.request.torrent.orEmpty() }
            torrentFiles.removeAll { (it.source as? TorrentSource.File)?.base64 !in failed }
            // With a pattern, the text is shorter than what it stands for.
            if (failures.size < items.size) {
                text.setTextAndPlaceCursorAtEnd(failures.map { it.item.request.url }.filter { it.isNotEmpty() }.joinToString("\n"))
                guess()
            }
        }
        return Adder.Outcome(items.size, outcome.added, failures, outcome.known)
    }

    private suspend fun start(id: ULong) = try {
        engine().resume(id)
    } catch (_: EngineException) {
        // It has begun by itself, or is complete already.
    }

    private fun now() = (System.currentTimeMillis() / 1000).toULong()
}
