package io.github.habibium.libredownloadmanager.ui

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.storage.StorageManager
import android.widget.Toast
import androidx.annotation.StringRes
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.net.toUri
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.Clipboard
import io.github.habibium.libredownloadmanager.LocalNetwork
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.SharedFiles
import io.github.habibium.libredownloadmanager.Step
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.Login
import io.github.habibium.libredownloadmanager.engine.Priority
import io.github.habibium.libredownloadmanager.engine.QueueMove
import io.github.habibium.libredownloadmanager.infos
import io.github.habibium.libredownloadmanager.isFinished
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** Something to answer before it happens. */
sealed interface Question {
    data class Cancel(val download: Download) : Question
    data class StartOver(val download: Download) : Question
    data class DeleteFile(val download: Download) : Question
    data class Limit(val download: Download) : Question
    data class Folder(val download: Download, /** Goes on there after a failure. */ val retries: Boolean) : Question
    data class Rename(val download: Download) : Question
    data class NewLink(val download: Download) : Question
    data class Start(val download: Download) : Question
    data class Login(val download: Download) : Question
}

/** What can be done with downloads, from the list, the details and the selection alike. */
@Stable
class Actions(
    private val app: App,
    private val context: Context,
    private val scope: CoroutineScope,
    val snackbars: SnackbarHostState,
    private val requestPermission: suspend (String) -> Boolean,
) {
    var question by mutableStateOf<Question?>(null)

    /** Of a download that turned out to be a web page. The list opens the form for it. */
    var videoPage by mutableStateOf<String?>(null)

    val fetchesVideos get() = downloads.fetchesVideos

    /** Set where there are settings to show. */
    var showSettings: (SettingsGroup) -> Unit = {}
    private val downloads get() = app.downloads

    fun open(download: Download) = when {
        // The archive may be gone after unpacking.
        download.unpacked != null && !File(download.path).exists() -> openUnpacked(download)
        else -> tell(SharedFiles.open(context, download.path))
    }

    fun openUnpacked(download: Download) = tell(SharedFiles.showFolder(context, download.unpacked ?: download.directory))

    fun unpack(download: Download) = downloads.launch { unpack(download.id) }

    fun share(download: Download) = tell(SharedFiles.share(context, download.path))

    fun showInFiles(download: Download) = tell(SharedFiles.showFolder(context, download.directory))

    fun pause(list: List<Download>) = list.filter { it.canPause }.forEach { downloads.launch { pause(it.id) } }

    fun resume(list: List<Download>) = list.filter { it.canResume }.forEach { downloads.launch { resume(it.id) } }

    /** Whatever its time or the hours for downloads say. */
    fun startNow(list: List<Download>) = list.filter { it.state == DownloadState.QUEUED }.forEach { downloads.launch { resume(it.id) } }

    /** Whether it waits for a time, and not only for a free place. */
    fun isPlanned(download: Download) = download.startAt != null ||
        download.state == DownloadState.QUEUED && downloads.status.value.waitsUntil != null

    fun moveInQueue(download: Download, to: QueueMove) = downloads.launch { moveInQueue(download.id, to) }

    fun prioritize(list: List<Download>, priority: Priority) =
        list.filter { !it.state.isFinished && it.priority != priority }.forEach {
            downloads.launch { setPriority(it.id, priority) }
        }

    fun cancel(download: Download) {
        if (download.downloaded > 0uL) question = Question.Cancel(download) else downloads.launch { cancel(download.id) }
    }

    /** Can be undone while the message about it is visible. */
    fun remove(list: List<Download>) {
        if (list.isEmpty()) return
        val removal = downloads.removeSoon(list)
        val message = if (list.size == 1) {
            context.getString(R.string.removed, list.single().filename)
        } else {
            context.resources.getQuantityString(R.plurals.removed_many, list.size, list.size)
        }
        scope.launch {
            snackbars.currentSnackbarData?.dismiss()
            try {
                val result = snackbars.showSnackbar(message, context.getString(R.string.undo), duration = SnackbarDuration.Long)
                if (result == SnackbarResult.ActionPerformed) downloads.undo(removal)
            } finally {
                // Does nothing after an undo. Also reached when the screen goes.
                downloads.finishRemoval(removal)
            }
        }
    }

    fun clearFinished() {
        remove(downloads.items.value.infos().filter { it.state.isFinished })
    }

    fun startOver(download: Download) = downloads.launch {
        if (download.downloaded > 0uL) cancel(download.id)
        resume(download.id)
    }

    /** A name that is taken there gets a number. */
    fun moveTo(directory: String, download: Download, retries: Boolean) = downloads.launch {
        val moved = relocate(download.id, null, directory)
        if (retries && moved.canResume) resume(moved.id)
        if (moved.filename != download.filename) tell(context.getString(R.string.now_called, moved.filename))
    }

    suspend fun rename(download: Download, name: String) {
        val renamed = downloads.engine().relocate(download.id, name, null)
        if (renamed.filename != name) tell(context.getString(R.string.now_called, renamed.filename))
    }

    fun copy(@StringRes label: Int, text: String) {
        val clip = ClipData.newPlainText(context.getString(label), text)
        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
        Clipboard.ignore(context, app.preferences)
        // Later versions confirm this themselves.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            Toast.makeText(context, R.string.copied, Toast.LENGTH_SHORT).show()
        }
    }

    /** A way out of a failure, see [io.github.habibium.libredownloadmanager.Help]. */
    fun take(step: Step, download: Download) {
        when (step) {
            Step.Retry -> resume(listOf(download))
            Step.StartOver ->
                if (download.downloaded > 0uL) question = Question.StartOver(download) else startOver(download)
            Step.ChooseFolder -> question = Question.Folder(download, retries = true)
            Step.FreeSpace -> freeSpace()
            Step.OpenLink -> browse(download.page ?: download.url)
            Step.OpenWebsite -> browse(download.page ?: download.url.toUri().run { "$scheme://$host/" })
            Step.GetNewLink -> getNewLink(download)
            Step.EnterLink -> question = Question.NewLink(download)
            Step.AddLogin -> question = Question.Login(download)
            Step.CheckProxy -> showSettings(SettingsGroup.Network)
            Step.CheckPrograms -> showSettings(SettingsGroup.Videos)
            Step.AllowLocalNetwork -> scope.launch {
                if (requestPermission(LocalNetwork.PERMISSION)) {
                    resume(listOf(download))
                } else {
                    tell(context.getString(R.string.local_blocked))
                }
            }
        }
    }

    /** Android tells no app what is clicked in a browser, so the user has to share the link. */
    private fun getNewLink(download: Download) {
        downloads.awaited.value = download.id
        browse(download.page ?: return)
        Toast.makeText(context, R.string.share_new_link, Toast.LENGTH_LONG).show()
    }

    fun freeSpace() = start(Intent(StorageManager.ACTION_MANAGE_STORAGE))

    private fun browse(link: String) = start(Intent(Intent.ACTION_VIEW, link.toUri()))

    private fun start(intent: Intent) = try {
        context.startActivity(intent)
    } catch (_: ActivityNotFoundException) {
        tell(context.getString(R.string.no_app_for_this))
    }

    fun tell(message: String?) {
        if (message != null) scope.launch { snackbars.showSnackbar(message) }
    }
}

@Composable
fun rememberActions(app: App): Actions {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val snackbars = remember { SnackbarHostState() }
    val requestPermission = rememberPermissionRequest()
    return remember { Actions(app, context, scope, snackbars, requestPermission) }
}

@Composable
fun Questions(app: App, actions: Actions) {
    val question = actions.question ?: return
    val downloads = app.downloads
    val done = { actions.question = null }
    when (question) {
        is Question.Cancel -> ConfirmDialog(
            title = stringResource(R.string.cancel_title),
            text = stringResource(R.string.cancel_text, question.download.filename),
            confirm = stringResource(R.string.cancel_confirm),
            onConfirm = {
                done()
                downloads.launch { cancel(question.download.id) }
            },
            onDismiss = done,
        )
        is Question.StartOver -> ConfirmDialog(
            title = stringResource(R.string.start_over_title),
            text = stringResource(R.string.cancel_text, question.download.filename),
            confirm = stringResource(R.string.start_over),
            onConfirm = {
                done()
                actions.startOver(question.download)
            },
            onDismiss = done,
        )
        is Question.Folder -> FolderDialog(
            question.download.directory,
            onConfirm = { directory ->
                done()
                if (directory != question.download.directory) actions.moveTo(directory, question.download, question.retries)
            },
            onDismiss = done,
        )
        is Question.Rename -> RenameDialog(question.download, done) { actions.rename(question.download, it) }
        is Question.NewLink -> NewLinkDialog(question.download, done) { downloads.renew(question.download.id, it) }
        is Question.Start -> StartDialog(listOf(question.download), done) { time ->
            done()
            if (time == null) {
                actions.startNow(listOf(question.download))
            } else {
                downloads.launch { setStartAt(question.download.id, time) }
            }
        }
        is Question.Login -> LoginDialog(siteOf(question.download.url), "", done) { host, name, password ->
            downloads.engine().setLogin(host, name, password)
            actions.resume(listOf(question.download))
        }
        is Question.DeleteFile -> ConfirmDialog(
            title = stringResource(R.string.delete_title),
            text = stringResource(R.string.delete_text, question.download.filename, folderName(question.download.directory)),
            confirm = stringResource(R.string.delete),
            onConfirm = {
                done()
                downloads.launch { remove(question.download.id, deleteFile = true) }
            },
            onDismiss = done,
        )
        is Question.Limit -> SpeedLimitDialog(
            name = question.download.filename,
            limit = question.download.speedLimit,
            onConfirm = { limit ->
                done()
                downloads.launch { setSpeedLimit(question.download.id, limit) }
            },
            onDismiss = done,
        )
    }
}
