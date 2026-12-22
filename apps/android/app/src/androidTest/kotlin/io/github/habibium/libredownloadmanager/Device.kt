package io.github.habibium.libredownloadmanager

import androidx.test.platform.app.InstrumentationRegistry
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import java.io.File
import java.io.FileInputStream
import java.security.MessageDigest
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeout

/** The test server of this repository, on port 8800 of the computer: `adb reverse tcp:8800 tcp:8800`. */
const val SERVER = "http://127.0.0.1:8800"

val app get() = App.of(InstrumentationRegistry.getInstrumentation().targetContext)

/** Runs as the user of `adb shell`, for the system another app. */
fun shell(command: String): String {
    val output = InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(command)
    return FileInputStream(output.fileDescriptor).use { it.readBytes().decodeToString() }.also { output.close() }
}

suspend fun awaitDownload(id: ULong, what: String, condition: (Download) -> Boolean): Download {
    var last: Download? = null
    try {
        return withTimeout(30.seconds) {
            while (true) {
                last = app.downloads.engine().get(id)
                last?.takeIf(condition)?.let { return@withTimeout it }
                delay(20.milliseconds)
            }
            error("unreachable")
        }
    } catch (timeout: kotlinx.coroutines.TimeoutCancellationException) {
        throw AssertionError("$what never happened: ${last?.statusText}, ${last?.sizeText}", timeout)
    }
}

suspend fun awaitState(id: ULong, state: DownloadState) = awaitDownload(id, "$state") { it.state == state }

fun sha256(file: File): String {
    val digest = MessageDigest.getInstance("SHA-256")
    file.inputStream().use { input ->
        val buffer = ByteArray(1 shl 16)
        while (true) digest.update(buffer, 0, input.read(buffer).takeIf { it > 0 } ?: break)
    }
    return digest.digest().joinToString("") { "%02x".format(it) }
}

/** Removes everything a test has added, together with its files. */
suspend fun clearDownloads() {
    val engine = app.downloads.engine()
    engine.list().forEach { engine.remove(it.id, deleteFile = true) }
    app.preferences.setUnmeteredOnly(false)
}
