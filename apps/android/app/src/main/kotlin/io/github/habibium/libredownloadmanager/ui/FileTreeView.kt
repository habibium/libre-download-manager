package io.github.habibium.libredownloadmanager.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TriStateCheckbox
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.Choice
import io.github.habibium.libredownloadmanager.FileNode
import io.github.habibium.libredownloadmanager.Format
import io.github.habibium.libredownloadmanager.R

/**
 * A file or folder of a torrent. A tap on a folder opens it, a tap on a file chooses it. [showProgress] is for
 * torrents that are in the list already.
 */
@Composable
fun FileRow(
    node: FileNode,
    choice: Choice,
    open: Boolean,
    showProgress: Boolean,
    onChoose: (Boolean) -> Unit,
    onOpen: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val chosen = choice != Choice.None
    // Deep folders must leave room for the names.
    val indent = (node.depth * 20).coerceAtMost(80).dp
    val folderState = stringResource(if (open) R.string.folder_open else R.string.folder_closed)
    Row(
        modifier
            .fillMaxWidth()
            .clickable(
                onClickLabel = if (node.isFolder) stringResource(if (open) R.string.close_folder else R.string.open_folder) else null,
                onClick = { if (node.isFolder) onOpen() else onChoose(!chosen) },
            )
            .semantics { if (node.isFolder) stateDescription = folderState }
            .heightIn(min = 52.dp)
            .padding(start = 4.dp + indent, top = 4.dp, end = 16.dp, bottom = 4.dp),
        Arrangement.spacedBy(4.dp),
        Alignment.CenterVertically,
    ) {
        val label = Modifier.semantics { contentDescription = node.name }
        if (node.isFolder) {
            val state = when (choice) {
                Choice.All -> ToggleableState.On
                Choice.Some -> ToggleableState.Indeterminate
                Choice.None -> ToggleableState.Off
            }
            TriStateCheckbox(state, onClick = { onChoose(choice != Choice.All) }, label)
        } else {
            Checkbox(chosen, onCheckedChange = onChoose, label)
        }
        if (LocalDensity.current.fontScale < 1.5f) {
            Symbol(if (node.isFolder) R.drawable.ic_folder else iconFor(node.name), Modifier.padding(end = 8.dp).size(20.dp))
        }
        Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
            Text(
                node.name,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodyMedium.asWritten(),
                color = if (chosen) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
            )
            val percent = Format.percent(node.downloaded, node.size)
            val details = if (showProgress && chosen && node.size > 0) "${Format.size(node.size)} · $percent %" else Format.size(node.size)
            Text(
                details.keepUnits(),
                style = MaterialTheme.typography.bodySmall.asWritten(),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (showProgress && chosen && node.size > 0 && percent < 100) {
                ShareBar(node.downloaded.toFloat() / node.size, MaterialTheme.colorScheme.primary, height = 4.dp)
            }
        }
        if (node.isFolder) Symbol(if (open) R.drawable.ic_expand_less else R.drawable.ic_expand_more)
    }
}
