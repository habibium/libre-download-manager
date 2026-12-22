package io.github.habibium.libredownloadmanager.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.Folders
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.SpeedLimit

/** [content] scrolls if the text is large or the screen low. */
@Composable
private fun QuestionDialog(
    title: String,
    confirm: String,
    dismiss: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
    content: @Composable () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(16.dp)) { content() }
        },
        confirmButton = { TextButton(onConfirm) { Text(confirm) } },
        dismissButton = { TextButton(onDismiss) { Text(dismiss) } },
    )
}

@Composable
fun ConfirmDialog(
    title: String,
    text: String,
    confirm: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
    dismiss: String = stringResource(R.string.keep),
) {
    QuestionDialog(title, confirm, dismiss, onConfirm, onDismiss) { Text(text) }
}

@Composable
fun RemoveDialog(text: String, offerFile: Boolean, onConfirm: (deleteFile: Boolean) -> Unit, onDismiss: () -> Unit) {
    var deleteFile by rememberSaveable { mutableStateOf(false) }
    QuestionDialog(
        title = stringResource(R.string.remove_title),
        confirm = stringResource(R.string.remove_confirm),
        dismiss = stringResource(R.string.keep),
        onConfirm = { onConfirm(deleteFile) },
        onDismiss = onDismiss,
    ) {
        Text(text)
        if (offerFile) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 48.dp)
                    .toggleable(deleteFile, role = Role.Checkbox, onValueChange = { deleteFile = it }),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Checkbox(deleteFile, onCheckedChange = null)
                Text(
                    stringResource(R.string.remove_file),
                    Modifier.padding(start = 12.dp),
                    color = MaterialTheme.colorScheme.onSurface,
                )
            }
        }
    }
}

@Composable
fun SpeedLimitDialog(name: String?, limit: ULong, onConfirm: (ULong) -> Unit, onDismiss: () -> Unit) {
    var limited by rememberSaveable { mutableStateOf(limit > 0uL) }
    val value = rememberTextFieldState(SpeedLimit.format(if (limit > 0uL) limit else SpeedLimit.DEFAULT))
    QuestionDialog(
        title = stringResource(R.string.speed_limit),
        confirm = stringResource(R.string.apply),
        dismiss = stringResource(R.string.dismiss),
        onConfirm = {
            val chosen = if (limited) SpeedLimit.parse(value.text.toString()) else 0uL
            if (chosen != null) onConfirm(chosen)
        },
        onDismiss = onDismiss,
    ) {
        if (name != null) Text(name)
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp)
                .toggleable(limited, role = Role.Switch, onValueChange = { limited = it }),
            Arrangement.SpaceBetween,
            Alignment.CenterVertically,
        ) {
            Text(stringResource(R.string.limit_speed), Modifier.weight(1f), MaterialTheme.colorScheme.onSurface)
            Switch(limited, onCheckedChange = null)
        }
        if (limited) SpeedField(value, showError = true)
    }
}

@Composable
fun FolderDialog(directory: String, onConfirm: (String) -> Unit, onDismiss: () -> Unit) {
    val current = remember(directory) { Folders.split(directory) ?: (Folders.Place.Downloads to "") }
    var place by rememberSaveable { mutableStateOf(current.first) }
    val subfolder = rememberTextFieldState(current.second)
    val checked = Folders.checkSubfolder(subfolder.text.toString())
    QuestionDialog(
        title = stringResource(R.string.folder_title),
        confirm = stringResource(R.string.select),
        dismiss = stringResource(R.string.dismiss),
        onConfirm = { if (checked != null) onConfirm(Folders.join(place, checked)) },
        onDismiss = onDismiss,
    ) {
        Text(stringResource(R.string.folder_text))
        Column(Modifier.selectableGroup()) {
            for (option in Folders.Place.entries) {
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 48.dp)
                        .selectable(option == place, role = Role.RadioButton, onClick = { place = option }),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    RadioButton(option == place, onClick = null)
                    Text(placeName(option), Modifier.padding(start = 12.dp), MaterialTheme.colorScheme.onSurface)
                }
            }
        }
        OutlinedTextField(
            state = subfolder,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.subfolder)) },
            isError = checked == null,
            supportingText = if (checked == null) {
                { Text(stringResource(R.string.subfolder_invalid)) }
            } else {
                null
            },
            lineLimits = TextFieldLineLimits.SingleLine,
        )
    }
}

@Composable
private fun placeName(place: Folders.Place) = stringResource(
    when (place) {
        Folders.Place.Downloads -> R.string.place_downloads
        Folders.Place.Documents -> R.string.place_documents
    },
)

/** "Downloads/Films" instead of the path. */
@Composable
fun folderName(directory: String): String {
    val (place, subfolder) = Folders.split(directory) ?: return directory
    return if (subfolder.isEmpty()) placeName(place) else "${placeName(place)}/$subfolder"
}
