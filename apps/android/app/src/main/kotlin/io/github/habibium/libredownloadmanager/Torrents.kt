package io.github.habibium.libredownloadmanager

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Base64
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.EngineInterface
import io.github.habibium.libredownloadmanager.engine.TorrentPreview
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runInterruptible

/** A torrent before it is added. */
sealed interface TorrentSource {
    /** A magnet link, for which other users send the list of files, or the address of a `.torrent` file. */
    data class Link(val link: String) : TorrentSource

    /** The content of a `.torrent` file. */
    class File(val name: String, val base64: String) : TorrentSource
}

/** What the engine does for torrents beyond its generated interface. */
interface TorrentCalls {
    suspend fun inspectTorrent(url: String?, torrent: String?): TorrentPreview
    suspend fun selectFiles(id: ULong, files: List<UInt>): Download
}

suspend fun EngineInterface.inspect(source: TorrentSource): TorrentPreview = when (source) {
    is TorrentSource.Link -> torrentCalls().inspectTorrent(source.link, null)
    is TorrentSource.File -> torrentCalls().inspectTorrent(null, source.base64)
}

suspend fun EngineInterface.choose(id: ULong, files: List<UInt>): Download = torrentCalls().selectFiles(id, files)

private fun EngineInterface.torrentCalls() = this as? TorrentCalls
    ?: throw EngineException.Invalid("this version cannot show the files of a torrent yet")

/** Reads torrent files that another app has handed over. */
object TorrentFiles {
    /** Torrents of terabytes stay below. */
    const val MAX_BYTES = 10 shl 20

    class Unreadable : IOException()

    suspend fun read(context: Context, uri: Uri): TorrentSource.File = runInterruptible(Dispatchers.IO) {
        // Only what a provider hands out. A path or our own files could be a trick to make this app read
        // what the sender may not.
        if (uri.scheme != ContentResolver.SCHEME_CONTENT || uri.authority == "${context.packageName}.files") {
            throw Unreadable()
        }
        try {
            val bytes = context.contentResolver.openInputStream(uri)?.use(::readAll) ?: throw Unreadable()
            TorrentSource.File(nameOf(context, uri), Base64.encodeToString(bytes, Base64.NO_WRAP))
        } catch (_: SecurityException) {
            throw Unreadable()
        } catch (_: IllegalArgumentException) {
            throw Unreadable()
        }
    }

    fun readAll(input: InputStream): ByteArray {
        val content = ByteArrayOutputStream()
        val buffer = ByteArray(1 shl 16)
        while (true) {
            val read = input.read(buffer)
            if (read < 0) break
            content.write(buffer, 0, read)
            if (content.size() > MAX_BYTES) throw Unreadable()
        }
        return content.toByteArray().also { if (!isTorrent(it)) throw Unreadable() }
    }

    /** A dictionary whose first key has a length. */
    private fun isTorrent(bytes: ByteArray) =
        bytes.size > 2 && bytes[0] == 'd'.code.toByte() && bytes[1].toInt().toChar() in '0'..'9'

    private fun nameOf(context: Context, uri: Uri): String {
        val name = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }
        return (name ?: uri.lastPathSegment.orEmpty()).removeSuffix(".torrent")
    }
}
