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
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AlertDialogDefaults
import androidx.compose.material3.BasicAlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.ProvideTextStyle
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.Folders
import io.github.habibium.libredownloadmanager.Links
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.SpeedLimit

/** [content] scrolls if the text is large or the screen low. */
@Composable
fun QuestionDialog(
    title: String,
    confirm: String,
    dismiss: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
    canConfirm: Boolean = true,
    content: @Composable () -> Unit,
) {
    if (isWindowLow) {
        LowDialog(title, confirm, dismiss, onConfirm, onDismiss, canConfirm, content)
        return
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(16.dp)) { content() }
        },
        confirmButton = { TextButton(onConfirm, enabled = canConfirm) { Text(confirm) } },
        dismissButton = { TextButton(onDismiss) { Text(dismiss) } },
    )
}

/** Scrolls as a whole, because a title and buttons that stay would leave no room for the rest. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun LowDialog(
    title: String,
    confirm: String,
    dismiss: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
    canConfirm: Boolean,
    content: @Composable () -> Unit,
) = BasicAlertDialog(onDismiss) {
    Surface(shape = AlertDialogDefaults.shape, color = AlertDialogDefaults.containerColor) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(24.dp), Arrangement.spacedBy(16.dp)) {
            Text(title, Modifier.semantics { heading() }, AlertDialogDefaults.titleContentColor, style = MaterialTheme.typography.headlineSmall)
            CompositionLocalProvider(LocalContentColor provides AlertDialogDefaults.textContentColor) {
                ProvideTextStyle(MaterialTheme.typography.bodyMedium, content)
            }
            Row(Modifier.align(Alignment.End), Arrangement.spacedBy(8.dp)) {
                TextButton(onDismiss) { Text(dismiss) }
                TextButton(onConfirm, enabled = canConfirm) { Text(confirm) }
            }
        }
    }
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
fun SpeedLimitDialog(
    name: String?,
    limit: ULong,
    onConfirm: (ULong) -> Unit,
    onDismiss: () -> Unit,
    title: String = stringResource(R.string.speed_limit),
    canBeOff: Boolean = true,
) {
    var limited by rememberSaveable { mutableStateOf(limit > 0uL || !canBeOff) }
    val value = rememberTextFieldState(SpeedLimit.format(if (limit > 0uL) limit else SpeedLimit.DEFAULT))
    QuestionDialog(
        title = title,
        confirm = stringResource(R.string.apply),
        dismiss = stringResource(R.string.dismiss),
        onConfirm = {
            val chosen = if (limited) SpeedLimit.parse(value.text.toString()) else 0uL
            if (chosen != null) onConfirm(chosen)
        },
        onDismiss = onDismiss,
    ) {
        if (name != null) Text(name)
        if (canBeOff) SwitchLine(stringResource(R.string.limit_speed), limited) { limited = it }
        if (limited) SpeedField(value, showError = true)
    }
}

/** In a dialog, which has margins of its own. */
@Composable
fun SwitchLine(label: String, checked: Boolean, onChange: (Boolean) -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(checked, role = Role.Switch, onValueChange = onChange),
    Arrangement.SpaceBetween,
    Alignment.CenterVertically,
) {
    Text(label, Modifier.weight(1f).padding(end = 16.dp), MaterialTheme.colorScheme.onSurface)
    Switch(checked, onCheckedChange = null)
}

/** One of several choices, which takes effect with the tap. */
@Composable
fun <T> ChoiceDialog(title: String, options: List<Pair<T, String>>, current: T, onConfirm: (T) -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()).selectableGroup()) {
                for ((option, label) in options) RadioRow(label, option == current) { onConfirm(option) }
            }
        },
        confirmButton = { TextButton(onDismiss) { Text(stringResource(R.string.dismiss)) } },
    )
}

@Composable
fun RadioRow(label: String, selected: Boolean, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).selectable(selected, role = Role.RadioButton, onClick = onClick),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RadioButton(selected, onClick = null)
        Text(label, Modifier.padding(start = 12.dp), MaterialTheme.colorScheme.onSurface)
    }
}

@Composable
fun PortDialog(port: Int, onConfirm: (Int) -> Unit, onDismiss: () -> Unit) {
    val text = rememberTextFieldState(if (port == 0) "" else port.toString())
    val entered = text.text.trim().toString()
    // Lower ones are reserved for the system.
    val value = if (entered.isEmpty()) 0 else entered.toIntOrNull()?.takeIf { it in 1024..65535 }
    QuestionDialog(
        title = stringResource(R.string.torrent_port),
        confirm = stringResource(R.string.apply),
        dismiss = stringResource(R.string.dismiss),
        onConfirm = { if (value != null) onConfirm(value) },
        onDismiss = onDismiss,
    ) {
        Text(stringResource(R.string.port_explanation))
        OutlinedTextField(
            state = text,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.port)) },
            placeholder = { Text(stringResource(R.string.automatic)) },
            isError = value == null,
            supportingText = if (value == null) {
                { Text(stringResource(R.string.port_invalid)) }
            } else {
                null
            },
            lineLimits = TextFieldLineLimits.SingleLine,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
        )
    }
}

/** Addresses of services, one per line. */
@Composable
fun AddressesDialog(
    title: String,
    explanation: String,
    addresses: List<String>,
    onConfirm: (List<String>) -> Unit,
    onDismiss: () -> Unit,
) {
    val text = rememberTextFieldState(addresses.joinToString("\n"))
    val entered = Links.lines(text.text.toString())
    val valid = entered.size <= MAX_ADDRESSES && entered.all { Links.isWebLink(it) && it.startsWith("https://", ignoreCase = true) }
    QuestionDialog(
        title = title,
        confirm = stringResource(R.string.apply),
        dismiss = stringResource(R.string.dismiss),
        onConfirm = { if (valid) onConfirm(entered) },
        onDismiss = onDismiss,
    ) {
        Text(explanation)
        OutlinedTextField(
            state = text,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.addresses)) },
            isError = !valid,
            supportingText = { Text(stringResource(if (valid) R.string.one_per_line else R.string.addresses_invalid, MAX_ADDRESSES)) },
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
        )
    }
}

private const val MAX_ADDRESSES = 16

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
            for (option in Folders.Place.entries) RadioRow(placeName(option), option == place) { place = option }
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
