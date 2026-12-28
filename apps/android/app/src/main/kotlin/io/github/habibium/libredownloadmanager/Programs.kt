package io.github.habibium.libredownloadmanager

import android.content.Context
import android.util.Base64
import io.github.habibium.libredownloadmanager.engine.MediaPrograms
import java.io.File
import java.io.IOException
import java.security.GeneralSecurityException
import java.security.KeyStore
import kotlin.concurrent.thread

/**
 * The programs for videos. Android starts programs only from the folder with the libraries of the app, so they came with it
 * under such names. `apps/android/programs/build.sh` makes them.
 */
object Programs {
    /** Null if this app came without them. */
    fun find(context: Context): MediaPrograms? {
        val folder = context.applicationInfo.nativeLibraryDir
        val python = File(folder, "libpython.so")
        if (!python.canExecute()) return null
        val own = File(context.noBackupFilesDir, "programs")
        // The system empties this one with every update of the app.
        val compiled = File(context.codeCacheDir, "python")
        val home = File(own, "home")
        for (needed in listOf(own, compiled, home)) needed.mkdirs()
        val certificates = File(own, "certificates.pem")
        if (certificates.exists()) thread { Certificates.write(certificates) } else Certificates.write(certificates)
        return MediaPrograms(
            ytDlp = listOf(python.path, "{yt-dlp}"),
            ytDlpFile = "$folder/libytdlp.so",
            updateDir = "$own/yt-dlp",
            environment = mapOf(
                "LD_LIBRARY_PATH" to folder,
                "LDM_COMPILED" to compiled.path,
                "SSL_CERT_FILE" to certificates.path,
                "HOME" to home.path,
            ),
            ffmpeg = "$folder/libffmpeg.so",
            jsRuntime = "quickjs:$folder/libqjs.so",
        )
    }
}

/** Those that Android trusts, with those of the user, for programs that do not ask Android. */
private object Certificates {
    fun write(file: File) {
        try {
            val store = KeyStore.getInstance("AndroidCAStore").apply { load(null) }
            val text = store.aliases().toList().sorted().mapNotNull(store::getCertificate).joinToString("") {
                "-----BEGIN CERTIFICATE-----\n${Base64.encodeToString(it.encoded, Base64.DEFAULT)}-----END CERTIFICATE-----\n"
            }
            if (file.exists() && file.readText() == text) return
            val new = File("${file.path}.new")
            new.writeText(text)
            new.renameTo(file)
        } catch (_: GeneralSecurityException) {
            // Without it, no site can be trusted, and yt-dlp says so.
        } catch (_: IOException) {
        }
    }
}
