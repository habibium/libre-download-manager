package io.github.habibium.libredownloadmanager.ui

import android.webkit.MimeTypeMap
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ProgressIndicatorDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.DownloadItem
import io.github.habibium.libredownloadmanager.Format
import io.github.habibium.libredownloadmanager.Help
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.Step
import io.github.habibium.libredownloadmanager.Waiting
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.Kind
import io.github.habibium.libredownloadmanager.engine.Priority
import io.github.habibium.libredownloadmanager.engine.QueueMove
import io.github.habibium.libredownloadmanager.isFinished
import kotlinx.coroutines.flow.first

/** What the button does that is always in reach. */
class MainAction(@param:DrawableRes val icon: Int, @param:StringRes val label: Int, val run: Actions.(Download) -> Unit) {
    companion object {
        private val open = MainAction(R.drawable.ic_open_in_new, R.string.open) { open(it) }
        private val pause = MainAction(R.drawable.ic_pause, R.string.pause) { pause(listOf(it)) }
        private val resume = MainAction(R.drawable.ic_play_arrow, R.string.resume) { resume(listOf(it)) }
        private val again = MainAction(R.drawable.ic_refresh, R.string.download_again) { resume(listOf(it)) }
        private val steps = Step.entries.associateWith { step -> MainAction(step.icon, step.label) { take(step, it) } }

        fun of(info: Download) = when (info.state) {
            DownloadState.COMPLETED, DownloadState.SEEDING -> open
            DownloadState.PAUSED -> resume
            DownloadState.FAILED -> steps.getValue(Help.of(info).steps.first())
            DownloadState.CANCELLED -> again
            else -> pause
        }
    }
}

@Composable
fun DownloadRow(
    item: DownloadItem,
    waiting: Waiting?,
    actions: Actions,
    /** Null while nothing is being selected, otherwise whether this one is. */
    selected: Boolean?,
    /** Its details are next to the list. */
    shown: Boolean,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val info = item.info
    val main = MainAction.of(info)
    var menuOpen by remember { mutableStateOf(false) }
    val largeText = LocalDensity.current.fontScale >= 1.5f
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.large,
        color = if (selected == true || shown) MaterialTheme.colorScheme.secondaryContainer else cardColor,
    ) {
        Row(
            modifier = Modifier
                .combinedClickable(
                    onClickLabel = stringResource(if (selected == null) R.string.show_details else R.string.select),
                    onLongClickLabel = stringResource(R.string.select),
                    onLongClick = onLongClick,
                    onClick = onClick,
                )
                .semantics { if (selected != null) this.selected = selected }
                .padding(start = 16.dp, top = 12.dp, end = 4.dp, bottom = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // Only decoration, and large text needs the space.
            if (selected != null) {
                RoundIcon(
                    if (selected) R.drawable.ic_check else iconFor(info),
                    40.dp,
                    Modifier.padding(end = 16.dp),
                    if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceContainerHighest,
                )
            } else if (!largeText) {
                RoundIcon(iconFor(info), 40.dp, Modifier.padding(end = 16.dp))
            }
            Column(Modifier.weight(1f).padding(end = 4.dp), Arrangement.spacedBy(6.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        info.filename,
                        Modifier.weight(1f, fill = false),
                        maxLines = if (largeText) 4 else 2,
                        overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.titleSmall.asName(),
                    )
                    Marks(info)
                }
                // No bar for an unknown length: an endless animation says less than the numbers below.
                if (info.fraction != null && !info.state.isFinished && !info.hasFile) {
                    LinearProgressIndicator(
                        progress = { item.info.fraction?.toFloat() ?: 0f },
                        modifier = Modifier.fillMaxWidth(),
                        color = progressColor(info.state),
                        // The usual track has the colour of a selected row.
                        trackColor = if (selected == true || shown) cardColor else ProgressIndicatorDefaults.linearTrackColor,
                    )
                }
                val summary = summary(info, waiting)
                Text(
                    summary.keepUnits(),
                    Modifier.spoken(summary),
                    maxLines = if (largeText) 8 else 4,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (info.state == DownloadState.FAILED) {
                        MaterialTheme.colorScheme.error
                    } else {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    },
                )
            }
            if (selected == null) {
                SymbolButton(main.icon, main.label, onClick = { main.run(actions, item.info) })
                Box {
                    IconButton({ menuOpen = true }) {
                        Symbol(R.drawable.ic_more_vert, description = stringResource(R.string.more_actions, info.filename))
                    }
                    DropdownMenu(menuOpen, onDismissRequest = { menuOpen = false }) {
                        DownloadMenu(info, actions, withMain = true, onDone = { menuOpen = false })
                    }
                }
            }
        }
    }
}

/** Only what is out of the ordinary. */
@Composable
fun Marks(info: Download) {
    val size = Modifier.size(18.dp)
    if (!info.state.isFinished && !info.hasFile) {
        when (info.priority) {
            Priority.HIGH -> Symbol(R.drawable.ic_priority_high, size, stringResource(R.string.high_priority))
            Priority.LOW -> Symbol(R.drawable.ic_priority_low, size, stringResource(R.string.low_priority))
            Priority.NORMAL -> {}
        }
    }
    if (info.verified && info.hasFile) Symbol(R.drawable.ic_verified, size, stringResource(R.string.verified))
}

@Composable
fun summary(info: Download, waiting: Waiting?): String {
    if (info.state == DownloadState.DOWNLOADING) {
        // Always two lines. Wrapped text would jump with every change of a digit.
        return "${info.sizeText}\n" + listOf(info.speedText, info.etaText).filter(String::isNotEmpty).joinToString(" · ")
    }
    if (info.state == DownloadState.SEEDING && waiting == null) {
        val sent = stringResource(R.string.sent_size, Format.size(info.uploaded))
        return "${info.statusText} · ${info.sizeText}\n" + listOf(sent, info.uploadText).filter(String::isNotEmpty).joinToString(" · ")
    }
    // Without a network, a planned download still waits for its time first.
    if (!info.state.waits || waiting == null || info.startAt != null) return Help.plain(info.summary)
    val reason = stringResource(waiting.text)
    return if (info.sizeText.isEmpty()) reason else stringResource(R.string.waiting_with_size, reason, info.sizeText)
}

/** Whether it stands still without a network that may be used. */
val DownloadState.waits get() = this == DownloadState.QUEUED || this == DownloadState.SEEDING

private enum class Submenu(@param:StringRes val label: Int) { Queue(R.string.queue), Priority(R.string.priority) }

/** Everything that is possible now. [withMain] also what a button next to the menu does. */
@Composable
fun DownloadMenu(info: Download, actions: Actions, withMain: Boolean, onDone: () -> Unit) {
    var submenu by remember { mutableStateOf<Submenu?>(null) }

    @Composable
    fun entry(@StringRes label: Int, @DrawableRes icon: Int? = null, run: () -> Unit) = DropdownMenuItem(
        text = { Text(stringResource(label)) },
        trailingIcon = icon?.let { { Symbol(it, Modifier.size(20.dp)) } },
        onClick = {
            onDone()
            run()
        },
    )

    @Composable
    fun open(menu: Submenu) = DropdownMenuItem(
        text = { Text(stringResource(menu.label)) },
        trailingIcon = { Symbol(R.drawable.ic_chevron_right, Modifier.size(20.dp)) },
        onClick = { submenu = menu },
    )

    submenu?.let { menu ->
        DropdownMenuItem(
            text = { Text(stringResource(menu.label), style = MaterialTheme.typography.titleSmall) },
            leadingIcon = { Symbol(R.drawable.ic_arrow_back, Modifier.size(20.dp), stringResource(R.string.back)) },
            onClick = { submenu = null },
        )
        when (menu) {
            Submenu.Queue -> for ((move, label) in queueMoves) entry(label) { actions.moveInQueue(info, move) }
            Submenu.Priority -> for ((priority, label) in priorities) {
                entry(label, R.drawable.ic_check.takeIf { priority == info.priority }) { actions.prioritize(listOf(info), priority) }
            }
        }
        return
    }

    val state = info.state
    val unfinished = !state.isFinished && !info.hasFile
    val main = MainAction.of(info)
    if (withMain) entry(main.label) { main.run(actions, info) }
    if (state == DownloadState.FAILED && main.label != R.string.retry) entry(R.string.retry) { actions.resume(listOf(info)) }
    if (state == DownloadState.SEEDING) entry(R.string.stop_seeding) { actions.pause(listOf(info)) }
    if (actions.isPlanned(info) && state == DownloadState.QUEUED) entry(R.string.start_now) { actions.startNow(listOf(info)) }
    if (info.canStartLater) {
        entry(if (info.startAt != null) R.string.change_time_menu else R.string.start_later_menu) { actions.question = Question.Start(info) }
    }
    if (info.isPage && info.hasFile && actions.fetchesVideos) entry(R.string.look_for_video) { actions.videoPage = info.url }
    if (info.unpacked != null) {
        entry(R.string.open_unpacked) { actions.openUnpacked(info) }
    } else if (info.canBeUnpacked) {
        entry(R.string.unpack) { actions.unpack(info) }
    }
    if (info.hasFile) {
        if (info.kind != Kind.TORRENT) entry(R.string.share) { actions.share(info) }
        entry(R.string.show_in_files) { actions.showInFiles(info) }
    }
    if (info.kind == Kind.HTTP && (state == DownloadState.FAILED || state == DownloadState.PAUSED)) {
        entry(R.string.enter_new_link_menu) { actions.question = Question.NewLink(info) }
    }
    if (unfinished) {
        if (state == DownloadState.QUEUED && info.startAt == null) open(Submenu.Queue)
        open(Submenu.Priority)
        entry(R.string.limit_speed_menu) { actions.question = Question.Limit(info) }
    }
    HorizontalDivider()
    if (info.canBeMoved) {
        entry(R.string.rename_menu) { actions.question = Question.Rename(info) }
        entry(R.string.move_menu) { actions.question = Question.Folder(info, retries = false) }
    }
    if (info.url.isNotEmpty()) entry(R.string.copy_link) { actions.copy(R.string.link, info.url) }
    HorizontalDivider()
    if (info.canCancel) entry(R.string.cancel_download) { actions.cancel(info) }
    entry(R.string.remove_menu) { actions.remove(listOf(info)) }
    if (info.hasFile) entry(R.string.delete_menu) { actions.question = Question.DeleteFile(info) }
}

private val queueMoves = listOf(
    QueueMove.EARLIER to R.string.move_up,
    QueueMove.LATER to R.string.move_down,
    QueueMove.FIRST to R.string.move_first,
    QueueMove.LAST to R.string.move_last,
)

val priorities = listOf(
    Priority.HIGH to R.string.high_priority,
    Priority.NORMAL to R.string.normal_priority,
    Priority.LOW to R.string.low_priority,
)

@DrawableRes
fun iconFor(info: Download): Int {
    val icon = iconFor(info.filename)
    return when {
        icon != R.drawable.ic_draft -> icon
        info.kind == Kind.TORRENT -> R.drawable.ic_hub
        // Until the page is read, its name has no ending.
        info.kind == Kind.MEDIA -> if (info.category == "music") R.drawable.ic_music_note else R.drawable.ic_movie
        else -> icon
    }
}

/** The same as those of the file types. Own categories have a tag. */
@DrawableRes
fun iconForCategory(id: String?): Int = when (id) {
    "video" -> R.drawable.ic_movie
    "music" -> R.drawable.ic_music_note
    "picture" -> R.drawable.ic_image
    "document" -> R.drawable.ic_description
    "program" -> R.drawable.ic_apps
    "archive" -> R.drawable.ic_folder_zip
    else -> R.drawable.ic_sell
}

@DrawableRes
fun iconFor(filename: String): Int {
    val extension = filename.substringAfterLast('.', "").lowercase()
    val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension).orEmpty()
    return when {
        extension in archives -> R.drawable.ic_folder_zip
        extension == "apk" -> R.drawable.ic_android
        type.startsWith("video/") -> R.drawable.ic_movie
        type.startsWith("audio/") -> R.drawable.ic_music_note
        type.startsWith("image/") -> R.drawable.ic_image
        type.startsWith("text/") || extension in documents -> R.drawable.ic_description
        else -> R.drawable.ic_draft
    }
}

private val archives = setOf("zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "xz", "zst", "iso", "img")

/** Those that the engine can unpack. */
private val unpackable = setOf("zip", "7z", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "tzst")

/** Finished archives that nobody has unpacked yet. */
val Download.canBeUnpacked get() = hasFile && unpacked == null && !isPage && filename.substringAfterLast('.', "").lowercase() in unpackable

private val Download.isAtWork get() = state == DownloadState.CHECKING || state == DownloadState.PROCESSING

/** Until its end, a video belongs to the program that fetches it. */
val Download.canBeMoved get() = !isAtWork && (kind != Kind.MEDIA || hasFile)
val Download.canStartLater get() = !state.isFinished && !hasFile && !isAtWork
private val documents = setOf("pdf", "epub", "doc", "docx", "odt", "xls", "xlsx", "ods", "ppt", "pptx", "odp", "rtf")
