package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.Cookie
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.EngineInterface
import io.github.habibium.libredownloadmanager.engine.Link
import io.github.habibium.libredownloadmanager.engine.LinkKind
import io.github.habibium.libredownloadmanager.engine.MediaPreview
import io.github.habibium.libredownloadmanager.engine.MediaQuality
import io.github.habibium.libredownloadmanager.engine.PageLinks
import io.github.habibium.libredownloadmanager.engine.Subtitle
import java.lang.reflect.Proxy

/** Everything that a test does not need fails. */
private val nothing = Proxy.newProxyInstance(EngineInterface::class.java.classLoader, arrayOf(EngineInterface::class.java)) { _, method, _ ->
    error("${method.name} is not expected")
} as EngineInterface

/** Reads links with a very simple idea of patterns, and remembers what is added. */
class FakeEngine(private val known: Set<String> = emptySet(), private val refused: Set<String> = emptySet()) : EngineInterface by nothing {
    val added = mutableListOf<AddRequest>()
    val resumed = mutableListOf<ULong>()
    var page = PageLinks("", emptyList())

    override fun readLinks(text: String): List<Link> = Links.lines(text).flatMap { line ->
        val pattern = Regex("\\[(\\d)-(\\d)]").find(line)
        when {
            !Links.isLink(line) -> emptyList()
            pattern == null -> listOf(linkTo(line))
            else -> {
                val (from, to) = pattern.destructured
                (from.toInt()..to.toInt()).map { linkTo(line.replace(pattern.value, "$it")) }
            }
        }
    }

    suspend fun addNew(request: AddRequest): ULong {
        if (request.refuseKnown && request.url in known) throw EngineException.Known(7u, "this download is in the list already")
        if (request.url in refused) throw EngineException.Invalid("not this one")
        added += request
        return added.size.toULong() + 100u
    }

    override suspend fun pageLinks(url: String, cookies: List<Cookie>): PageLinks {
        if (url in refused) throw EngineException.Rejected("the server answered 404 Not Found")
        return page
    }

    /** What is behind a page, or an error. */
    var media: Result<MediaPreview> = Result.success(clip)
    var looks = 0

    override suspend fun inspectMedia(url: String, cookies: List<Cookie>): MediaPreview {
        looks++
        return media.getOrThrow()
    }

    override suspend fun resume(id: ULong): Download {
        resumed += id
        return download(id.toInt())
    }
}

val clip = MediaPreview(
    url = "https://video.test/watch?v=1",
    title = "Clip",
    author = "Ada",
    site = "VideoTest",
    duration = 635u,
    isLive = false,
    thumbnail = null,
    qualities = listOf(
        MediaQuality(2160u, 60u, true, 1_300_000_000u),
        MediaQuality(1080u, 30u, false, 310_000_000u),
        MediaQuality(480u, 30u, false, null),
    ),
    audioSize = 10_000_000u,
    subtitles = listOf(Subtitle("bn", "Bangla", false), Subtitle("de", "", true), Subtitle("en-GB", "English", false)),
    entries = emptyList(),
)

fun linkTo(url: String, label: String = ""): Link {
    val name = url.substringAfterLast('/')
    val ending = name.substringAfterLast('.', "")
    val kind = when {
        Links.isTorrent(url) -> LinkKind.TORRENT
        "video.test" in url -> LinkKind.MEDIA
        ending.isEmpty() -> LinkKind.PAGE
        else -> LinkKind.FILE
    }
    val category = sampleSettings.categories.find { ending in it.extensions }?.id
    return Link(url, kind, name.takeIf { kind == LinkKind.FILE }, category, label)
}
