package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.Link
import io.github.habibium.libredownloadmanager.engine.LinkKind
import java.net.URLDecoder

/** Finds links in what was shared, pasted or typed, as long as the engine has not read it. */
object Links {
    /** Far more than anybody shares on purpose. */
    private const val MAX_TEXT = 200_000

    fun isLink(text: String): Boolean = has(setOf("http", "https", "ftp", "ftps"), text) || isMagnet(text)

    fun isMagnet(text: String): Boolean = text.startsWith("magnet:?", ignoreCase = true) &&
        text.contains("xt=urn:bt", ignoreCase = true) &&
        text.none { it.isWhitespace() || it.isISOControl() }

    /** Whether it leads to a torrent, as far as one can tell from the outside. */
    fun isTorrent(text: String): Boolean =
        isMagnet(text) || isWebLink(text) && text.substringBefore('?').substringBefore('#').endsWith(".torrent", ignoreCase = true)

    /** What a link to a torrent calls it, or null. */
    fun torrentName(text: String): String? {
        val name = if (isMagnet(text)) {
            Regex("[?&]dn=([^&]*)").find(text)?.groupValues?.get(1)?.replace('+', ' ')
        } else {
            text.substringBefore('?').substringBefore('#').substringAfterLast('/').dropLast(".torrent".length)
        }
        return try {
            name?.let { URLDecoder.decode(it.replace("+", "%2B"), "UTF-8") }?.takeIf(String::isNotBlank)
        } catch (_: IllegalArgumentException) {
            name
        }
    }

    /** What a browser can open. */
    fun isWebLink(text: String): Boolean = has(setOf("http", "https"), text)

    private fun has(schemes: Set<String>, text: String): Boolean {
        val host = text.substringAfter("://", "").takeWhile { it !in "/?#" }
        return text.substringBefore("://", "").lowercase() in schemes && host.isNotEmpty() &&
            text.none { it.isWhitespace() || it.isISOControl() }
    }

    /** For the screen. An address may hold a password, and somebody may look over the shoulder. */
    fun withoutPassword(link: String): String {
        val start = link.indexOf("://").takeIf { it >= 0 }?.plus(3) ?: return link
        val authority = link.substring(start).takeWhile { it !in "/?#" }
        val end = authority.lastIndexOf('@')
        val colon = authority.indexOf(':')
        if (colon < 0 || colon + 1 >= end) return link
        return link.substring(0, start + colon + 1) + "•••" + link.substring(start + end)
    }

    /** What can be said about a line before the engine has read it. */
    fun guess(line: String) = Link(line, if (isTorrent(line)) LinkKind.TORRENT else LinkKind.FILE, null, null, "")

    /** Every link in [text], without duplicates. */
    fun find(text: String): List<String> =
        text.take(MAX_TEXT).split(Regex("\\s+")).filter(::isLink).distinct()

    /** The links if [text] consists of nothing else, so that prose which merely mentions a link is left alone. */
    fun only(text: String): List<String>? =
        lines(text.take(MAX_TEXT)).takeIf { lines -> lines.isNotEmpty() && lines.all(::isLink) }

    /** What the user typed, one entry per line. Not checked: the engine explains what it does not accept. */
    fun lines(text: String): List<String> =
        text.lineSequence().map(String::trim).filter(String::isNotEmpty).distinct().toList()
}

/** The best name there is for people. */
val Link.title: String
    get() = filename?.ifEmpty { null }
        ?: (if (kind == LinkKind.TORRENT) Links.torrentName(url) else null)
        ?: label.ifEmpty { Links.withoutPassword(url) }
