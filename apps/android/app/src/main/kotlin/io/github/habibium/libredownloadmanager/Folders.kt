package io.github.habibium.libredownloadmanager

import android.os.Environment
import java.io.File

/**
 * The folders of the shared storage that an app may write to by path without access to all files. Others
 * could be picked, but the engine could not save there.
 */
object Folders {
    enum class Place { Downloads, Documents }

    val downloads: File get() = root(Place.Downloads)

    @Suppress("DEPRECATION") // Deprecated in favour of an interface that cannot continue a partial file by path.
    fun root(place: Place): File = Environment.getExternalStoragePublicDirectory(
        when (place) {
            Place.Downloads -> Environment.DIRECTORY_DOWNLOADS
            Place.Documents -> Environment.DIRECTORY_DOCUMENTS
        },
    )

    /** Null if [path] was not made from a [Place]. */
    fun split(path: String): Pair<Place, String>? = Place.entries.firstNotNullOfOrNull { place ->
        val root = root(place).path
        when {
            path == root -> place to ""
            path.startsWith("$root/") -> place to path.removePrefix("$root/")
            else -> null
        }
    }

    fun join(place: Place, subfolder: String): String = File(root(place), subfolder).path

    private const val FORBIDDEN = "\\:*?\"<>|"

    /** The tidied subfolder, or null if the shared storage would refuse it. */
    fun checkSubfolder(text: String): String? {
        val parts = text.split('/').map(String::trim).filter(String::isNotEmpty)
        val valid = parts.all { part ->
            !part.startsWith('.') && !part.endsWith('.') && part.toByteArray().size <= 200 &&
                part.none { it in FORBIDDEN || it.isISOControl() }
        }
        return parts.joinToString("/").takeIf { valid }
    }
}
