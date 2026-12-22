package io.github.habibium.libredownloadmanager.ui

import android.webkit.MimeTypeMap
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.DownloadItem
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.Waiting
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.isFinished

enum class RowAction { Open, Share, ShowInFiles, Pause, Resume, LimitSpeed, CopyLink, Cancel, Remove }

private class MainAction(val action: RowAction, @param:DrawableRes val icon: Int, @param:StringRes val label: Int)

private fun mainAction(state: DownloadState) = when (state) {
    DownloadState.COMPLETED -> MainAction(RowAction.Open, R.drawable.ic_open_in_new, R.string.open)
    DownloadState.PAUSED -> MainAction(RowAction.Resume, R.drawable.ic_play_arrow, R.string.resume)
    DownloadState.FAILED -> MainAction(RowAction.Resume, R.drawable.ic_refresh, R.string.retry)
    DownloadState.CANCELLED -> MainAction(RowAction.Resume, R.drawable.ic_refresh, R.string.download_again)
    else -> MainAction(RowAction.Pause, R.drawable.ic_pause, R.string.pause)
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun DownloadRow(
    item: DownloadItem,
    waiting: Waiting?,
    onAction: (RowAction, Download) -> Unit,
    modifier: Modifier = Modifier,
) {
    val info = item.info
    val main = mainAction(info.state)
    var menuOpen by remember { mutableStateOf(false) }
    val largeText = LocalDensity.current.fontScale >= 1.5f
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
        Row(
            modifier = Modifier
                .combinedClickable(
                    onClickLabel = stringResource(main.label),
                    onLongClickLabel = stringResource(R.string.more_options),
                    onLongClick = { menuOpen = true },
                    onClick = { onAction(main.action, item.info) },
                )
                .padding(start = 16.dp, top = 12.dp, end = 4.dp, bottom = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // Only decoration, and large text needs the space.
            if (!largeText) RoundIcon(iconFor(info.filename), 40.dp, Modifier.padding(end = 16.dp))
            Column(
                Modifier.weight(1f).padding(end = 4.dp),
                Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    info.filename,
                    maxLines = if (largeText) 4 else 2,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.titleSmall.asWritten(),
                )
                // No bar for an unknown length: an endless animation says less than the numbers below.
                if (info.fraction != null && !info.state.isFinished) {
                    LinearProgressIndicator(
                        progress = { item.info.fraction?.toFloat() ?: 0f },
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                Text(
                    summary(info, waiting).keepUnits(),
                    maxLines = if (largeText) 8 else 4,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall.asWritten(),
                    color = if (info.state == DownloadState.FAILED) {
                        MaterialTheme.colorScheme.error
                    } else {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    },
                )
            }
            SymbolButton(main.icon, main.label, onClick = { onAction(main.action, item.info) })
            Box {
                IconButton({ menuOpen = true }) {
                    Symbol(R.drawable.ic_more_vert, description = stringResource(R.string.more_actions, info.filename))
                }
                DropdownMenu(menuOpen, onDismissRequest = { menuOpen = false }) {
                    RowMenu(info.state) { action ->
                        menuOpen = false
                        onAction(action, item.info)
                    }
                }
            }
        }
    }
}

@Composable
private fun summary(info: Download, waiting: Waiting?): String {
    if (info.state == DownloadState.DOWNLOADING) {
        // Always two lines. Wrapped text would jump with every change of a digit.
        return "${info.sizeText}\n" + listOf(info.speedText, info.etaText).filter(String::isNotEmpty).joinToString(" · ")
    }
    if (info.state != DownloadState.QUEUED || waiting == null) return info.summary
    val reason = stringResource(waiting.text)
    return if (info.sizeText.isEmpty()) reason else stringResource(R.string.waiting_with_size, reason, info.sizeText)
}

/** Keeps "5.0 GB" on one line. */
private fun String.keepUnits() = replace(numberBeforeUnit, "\u00a0")

private val numberBeforeUnit = Regex("(?<=[0-9]) (?=[A-Za-z])")

@Composable
private fun RowMenu(state: DownloadState, onAction: (RowAction) -> Unit) {
    @Composable
    fun entry(action: RowAction, @StringRes label: Int) =
        DropdownMenuItem(text = { Text(stringResource(label)) }, onClick = { onAction(action) })

    val main = mainAction(state)
    entry(main.action, main.label)
    if (state == DownloadState.COMPLETED) {
        entry(RowAction.Share, R.string.share)
        entry(RowAction.ShowInFiles, R.string.show_in_files)
    }
    if (!state.isFinished) entry(RowAction.LimitSpeed, R.string.limit_speed_menu)
    entry(RowAction.CopyLink, R.string.copy_link)
    HorizontalDivider()
    if (!state.isFinished || state == DownloadState.FAILED) entry(RowAction.Cancel, R.string.cancel_download)
    entry(RowAction.Remove, R.string.remove_menu)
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
private val documents = setOf("pdf", "epub", "doc", "docx", "odt", "xls", "xlsx", "ods", "ppt", "pptx", "odp", "rtf")
