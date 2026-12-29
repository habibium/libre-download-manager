package io.github.habibium.libredownloadmanager

import android.content.Context
import androidx.annotation.StringRes
import java.io.File
import java.util.zip.ZipFile

/** This app and what it contains of other projects, with the texts that their licenses want to come along. */
enum class Licenses(
    @param:StringRes val project: Int,
    @param:StringRes val license: Int,
    private val files: List<String>,
    /** The text is in the archive that `programs/build.sh` makes. */
    val ofProgram: Boolean = true,
) {
    App(R.string.app_name, R.string.gpl_3_or_later, listOf("LICENSE"), ofProgram = false),
    Rust(R.string.rust_libraries, R.string.mit_and_others, listOf("rust-libraries.txt"), ofProgram = false),
    Android(R.string.android_libraries, R.string.apache_2, listOf("android-libraries.txt"), ofProgram = false),
    YtDlp(R.string.yt_dlp, R.string.unlicense, listOf("yt-dlp.txt")),
    Python(R.string.python, R.string.psf, listOf("python.txt")),
    OpenSsl(R.string.openssl, R.string.apache_2, listOf("openssl.txt")),
    Ffmpeg(R.string.ffmpeg, R.string.lgpl_3, listOf("COPYING.LGPLv3", "COPYING.GPLv3")),
    Lame(R.string.lame, R.string.lgpl_2, listOf("lame.txt")),
    QuickJs(R.string.quickjs, R.string.mit, listOf("quickjs.txt"));

    /** Paragraph by paragraph, because the whole is long. */
    fun read(context: Context): List<String> {
        val text = if (ofProgram) {
            ZipFile(File(context.applicationInfo.nativeLibraryDir, "libstdlib.so")).use { archive ->
                files.joinToString("\n\n") { archive.getInputStream(archive.getEntry("licenses/$it")).reader().readText() }
            }
        } else {
            files.joinToString("\n\n") { context.assets.open(it).reader().use { file -> file.readText() } }
        }
        return text.split(Regex("\n\\s*\n")).filter { it.isNotBlank() }
    }
}
