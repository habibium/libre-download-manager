package io.github.habibium.libredownloadmanager

import android.app.DownloadManager
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.DocumentsContract
import androidx.core.content.FileProvider
import java.io.File

/** Hands finished downloads to other apps. */
object SharedFiles {
    private fun uriOf(context: Context, file: File): Uri =
        FileProvider.getUriForFile(context, "${context.packageName}.files", file)

    /** Null on success, otherwise what to tell the user. */
    fun open(context: Context, path: String): String? {
        val file = File(path)
        if (!file.exists()) return context.getString(R.string.file_gone, file.name)
        // A torrent of several files is a folder.
        if (file.isDirectory) return showFolder(context, path)
        val uri = uriOf(context, file)
        val intent = Intent(Intent.ACTION_VIEW)
            .setDataAndType(uri, context.contentResolver.getType(uri))
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        return start(context, intent, context.getString(R.string.no_app_opens, file.name))
    }

    fun share(context: Context, path: String): String? {
        val file = File(path)
        if (!file.exists()) return context.getString(R.string.file_gone, file.name)
        val uri = uriOf(context, file)
        val intent = Intent(Intent.ACTION_SEND)
            .setType(context.contentResolver.getType(uri))
            .putExtra(Intent.EXTRA_STREAM, uri)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        // The preview of the share sheet reads the file as well.
        intent.clipData = ClipData.newRawUri(file.name, uri)
        return start(context, Intent.createChooser(intent, null), context.getString(R.string.no_app_opens, file.name))
    }

    /** Opens the folder in the Files app, or all downloads where that app cannot do so. */
    fun showFolder(context: Context, directory: String): String? {
        val storage = "${Environment.getExternalStorageDirectory().path}/"
        if (directory.startsWith(storage)) {
            val folder = DocumentsContract.buildDocumentUri(
                "com.android.externalstorage.documents",
                "primary:${directory.removePrefix(storage)}",
            )
            val intent = Intent(Intent.ACTION_VIEW).setDataAndType(folder, DocumentsContract.Document.MIME_TYPE_DIR)
            if (start(context, intent, "") == null) return null
        }
        return start(context, Intent(DownloadManager.ACTION_VIEW_DOWNLOADS), context.getString(R.string.no_files_app))
    }

    private fun start(context: Context, intent: Intent, otherwise: String): String? = try {
        context.startActivity(intent)
        null
    } catch (_: ActivityNotFoundException) {
        otherwise
    } catch (_: SecurityException) {
        otherwise
    }
}
