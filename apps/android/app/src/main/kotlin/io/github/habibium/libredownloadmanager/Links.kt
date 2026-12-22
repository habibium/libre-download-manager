package io.github.habibium.libredownloadmanager

/** Finds web links in what was shared, pasted or typed. */
object Links {
    /** Far more than anybody shares on purpose. */
    private const val MAX_TEXT = 200_000

    fun isLink(text: String): Boolean {
        val scheme = text.substringBefore("://", "")
        val host = text.substringAfter("://", "").takeWhile { it !in "/?#" }
        return (scheme.equals("http", ignoreCase = true) || scheme.equals("https", ignoreCase = true)) &&
            host.isNotEmpty() &&
            text.none { it.isWhitespace() || it.isISOControl() }
    }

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
