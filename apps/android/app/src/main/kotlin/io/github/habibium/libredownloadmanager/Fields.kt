package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.Category
import io.github.habibium.libredownloadmanager.engine.ProxyMode
import io.github.habibium.libredownloadmanager.engine.ProxySettings
import java.net.URLDecoder
import java.net.URLEncoder
import java.util.UUID

/** A proxy in the parts that people know. */
data class ProxyFields(
    /** Without name and password: "socks5://proxy.example.org:1080" */
    val address: String,
    val username: String,
    val password: String,
    /** Separated by commas or spaces. */
    val bypass: String,
    /** Everything in the network around this device is reached without the proxy. */
    val skipsLocalNetwork: Boolean,
) {
    /** For the engine, or null if this is not the address of a proxy. */
    fun settings(): ProxySettings? {
        val address = address.trim().let { if ("://" in it) it else "http://$it" }
        val scheme = address.substringBefore("://").lowercase()
        val rest = address.substringAfter("://")
        if (scheme !in schemes || !hostAndPort.matches(rest)) return null
        val login = if (username.isEmpty()) "" else encode(username) + (if (password.isEmpty()) "" else ":${encode(password)}") + "@"
        return ProxySettings(ProxyMode.MANUAL, "$scheme://$login$rest", bypassed())
    }

    private fun bypassed(): List<String> {
        val names = bypass.split(',', ';', ' ', '\n').map(String::trim).filter { it.isNotEmpty() && it != LOCAL }
        return (if (skipsLocalNetwork) listOf(LOCAL) else emptyList()) + names
    }

    companion object {
        /** In the list of the engine: the network around this device. */
        const val LOCAL = "<local>"
        private val hostAndPort = Regex("""(\[[0-9a-fA-F:.]+]|[^\s/?#:@\[\]]+)(:\d{1,5})?/?""")
        private val schemes = setOf("http", "https", "socks5", "socks5h")

        fun of(settings: ProxySettings): ProxyFields {
            val scheme = settings.url.substringBefore("://", "")
            val rest = settings.url.substringAfter("://", settings.url)
            val authority = rest.takeWhile { it !in "/?#" }
            val login = authority.substringBeforeLast('@', "")
            return ProxyFields(
                address = if (settings.url.isEmpty()) "" else "$scheme://${rest.removePrefix("$login@")}",
                username = decode(login.substringBefore(':')),
                password = decode(login.substringAfter(':', "")),
                bypass = settings.bypass.filter { it != LOCAL }.joinToString(", "),
                skipsLocalNetwork = LOCAL in settings.bypass,
            )
        }

        /** What does not belong into an address could otherwise end the name or the password too early. */
        private fun encode(text: String) = URLEncoder.encode(text, "UTF-8").replace("+", "%20")

        private fun decode(text: String) = try {
            URLDecoder.decode(text.replace("+", "%2B"), "UTF-8")
        } catch (_: IllegalArgumentException) {
            text
        }
    }
}

/** A category while somebody edits it. */
data class CategoryFields(val id: String, val name: String, val folder: String, /** "mp4 mkv webm" */ val extensions: String) {
    constructor(category: Category) : this(category.id, category.name, category.folder, category.extensions.joinToString(" "))

    /** Null as long as something is missing or wrong. Without a folder it gets one with its name. */
    fun category(): Category? {
        val endings = extensions.lowercase().split(',', ';', ' ', '\n').map { it.trim { letter -> letter in ".* \t" } }
            .filter(String::isNotEmpty).distinct()
        val wanted = folder.trim().ifEmpty { name.map { if (it in "/\\:*?\"<>|") '-' else it }.joinToString("").trim(' ', '.') }
        val place = Folders.checkSubfolder(wanted)
        if (name.isBlank() || endings.isEmpty() || place.isNullOrEmpty()) return null
        return Category(id, name.trim(), place, endings)
    }

    companion object {
        fun new() = CategoryFields("own-${UUID.randomUUID().toString().take(8)}", "", "", "")
    }
}
