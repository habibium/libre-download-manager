package io.github.habibium.libredownloadmanager

import androidx.test.platform.app.InstrumentationRegistry
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import java.io.File
import java.io.Closeable
import java.io.FileInputStream
import java.io.IOException
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.security.MessageDigest
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.concurrent.thread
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

suspend fun awaitDownload(id: ULong, what: String, patience: Duration = 30.seconds, condition: (Download) -> Boolean): Download {
    var last: Download? = null
    try {
        return withTimeout(patience) {
            while (true) {
                last = app.downloads.engine().get(id)
                last.takeIf(condition)?.let { return@withTimeout it }
                delay(20.milliseconds)
            }
            error("unreachable")
        }
    } catch (timeout: kotlinx.coroutines.TimeoutCancellationException) {
        throw AssertionError("$what never happened: ${last?.statusText}, ${last?.sizeText}", timeout)
    }
}

suspend fun awaitState(id: ULong, state: DownloadState, patience: Duration = 30.seconds) =
    awaitDownload(id, "$state", patience) { it.state == state }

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

/** Answers on this device, for what the test server of the repository does not have. */
class LittleServer : Closeable {
    class Answer(val content: ByteArray, val type: String = "application/octet-stream", val status: String = "200 OK", val headers: String = "")

    private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val address = "http://127.0.0.1:${socket.localPort}"

    /** Gets the path and all headers. */
    @Volatile
    var answer: (String, List<String>) -> Answer = { _, _ -> missing }
    val missing = Answer(ByteArray(0), status = "404 Not Found")

    init {
        thread(isDaemon = true) {
            while (true) {
                val client = try {
                    socket.accept()
                } catch (_: IOException) {
                    return@thread
                }
                thread(isDaemon = true) { runCatching { client.use(::serve) } }
            }
        }
    }

    private fun serve(client: Socket) {
        val lines = generateSequence(client.getInputStream().bufferedReader()::readLine).takeWhile { it.isNotEmpty() }.toList()
        val answer = answer(lines.first().split(' ')[1], lines.drop(1))
        val head = "HTTP/1.1 ${answer.status}\r\nContent-Type: ${answer.type}\r\nContent-Length: ${answer.content.size}\r\n" +
            "${answer.headers}Connection: close\r\n\r\n"
        client.getOutputStream().run {
            write(head.toByteArray())
            write(answer.content)
            flush()
        }
    }

    override fun close() = socket.close()
}
