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
import io.github.habibium.libredownloadmanager.LocalNetwork
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.SharedFiles
import io.github.habibium.libredownloadmanager.Step
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.Kind
import io.github.habibium.libredownloadmanager.engine.Priority
import io.github.habibium.libredownloadmanager.infos
import io.github.habibium.libredownloadmanager.isFinished
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** Something to answer before it happens. */
sealed interface Question {
    data class Cancel(val download: Download) : Question
    data class StartOver(val download: Download) : Question
    data class DeleteFile(val download: Download) : Question
    data class Limit(val download: Download) : Question
    data class Folder(val download: Download) : Question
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
    private val downloads get() = app.downloads

    fun open(download: Download) = tell(SharedFiles.open(context, download.path))

    fun share(download: Download) = tell(SharedFiles.share(context, download.path))

    fun showInFiles(download: Download) = tell(SharedFiles.showFolder(context, download.directory))

    fun pause(list: List<Download>) = list.filter { it.canPause }.forEach { downloads.launch { pause(it.id) } }

    fun resume(list: List<Download>) = list.filter { it.canResume }.forEach { downloads.launch { resume(it.id) } }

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

    /** The engine cannot move a download, so this adds it again and drops the failed one. */
    fun moveTo(directory: String, download: Download) = downloads.launch {
        val details = details(download.id)
        val request = AddRequest(
            url = download.url,
            directory = directory,
            filename = download.filename.takeIf { download.kind == Kind.HTTP },
            speedLimit = download.speedLimit,
            priority = download.priority,
            checksum = details.checksum.takeIf { download.kind == Kind.HTTP },
            files = details.torrent?.files?.filter { it.selected }?.map { it.index }?.ifEmpty { null },
        )
        add(request)
        remove(download.id, deleteFile = false)
    }

    fun copy(@StringRes label: Int, text: String) {
        val clip = ClipData.newPlainText(context.getString(label), text)
        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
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
            Step.ChooseFolder -> question = Question.Folder(download)
            Step.FreeSpace -> freeSpace()
            Step.OpenLink -> browse(download.url)
            Step.OpenWebsite -> browse(download.url.toUri().run { "$scheme://$authority/" })
            Step.AllowLocalNetwork -> scope.launch {
                if (requestPermission(LocalNetwork.PERMISSION)) {
                    resume(listOf(download))
                } else {
                    tell(context.getString(R.string.local_blocked))
                }
            }
        }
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
                actions.moveTo(directory, question.download)
            },
            onDismiss = done,
        )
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
