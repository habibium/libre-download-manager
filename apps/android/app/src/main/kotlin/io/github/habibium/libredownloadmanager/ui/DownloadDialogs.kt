package io.github.habibium.libredownloadmanager.ui

import android.content.ActivityNotFoundException
import android.content.Intent
import android.os.Build
import android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS
import android.provider.Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimeInput
import androidx.compose.material3.TimePicker
import androidx.compose.material3.TimePickerDialog
import androidx.compose.material3.TimePickerDialogDefaults
import androidx.compose.material3.TimePickerDisplayMode
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.habibium.libredownloadmanager.Clipboard
import io.github.habibium.libredownloadmanager.Links
import io.github.habibium.libredownloadmanager.Moments
import io.github.habibium.libredownloadmanager.Plans
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.WakeUp
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.reason
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.ZonedDateTime
import kotlinx.coroutines.launch

/** A question whose answer the engine may refuse. It stays open then and says why. */
@Composable
fun FormDialog(
    title: String,
    confirm: String,
    canConfirm: Boolean,
    onDismiss: () -> Unit,
    /** The dialog closes after it. */
    onConfirm: suspend () -> Unit,
    content: @Composable () -> Unit,
) {
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    var error by rememberSaveable { mutableStateOf<String?>(null) }
    QuestionDialog(
        title,
        confirm,
        dismiss = stringResource(R.string.dismiss),
        onConfirm = {
            busy = true
            error = null
            scope.launch {
                try {
                    onConfirm()
                    onDismiss()
                } catch (failure: EngineException) {
                    error = failure.reason
                } finally {
                    busy = false
                }
            }
        },
        onDismiss,
        canConfirm = canConfirm && !busy,
    ) {
        content()
        error?.let {
            Text(
                it,
                Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                color = MaterialTheme.colorScheme.error,
            )
        }
    }
}

@Composable
fun RenameDialog(download: Download, onDismiss: () -> Unit, onConfirm: suspend (String) -> Unit) {
    val name = rememberTextFieldState(download.filename)
    val entered = name.text.trim().toString()
    FormDialog(
        stringResource(R.string.rename),
        stringResource(R.string.rename),
        canConfirm = entered.isNotEmpty() && entered != download.filename,
        onDismiss,
        onConfirm = { onConfirm(entered) },
    ) {
        OutlinedTextField(
            state = name,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.new_name)) },
            lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 4),
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
        )
    }
}

@Composable
fun NewLinkDialog(download: Download, onDismiss: () -> Unit, onConfirm: suspend (String) -> Unit) {
    val context = LocalContext.current
    val link = rememberTextFieldState()
    val entered = link.text.trim().toString()
    FormDialog(
        stringResource(R.string.new_link),
        stringResource(R.string.go_on),
        canConfirm = Links.isLink(entered),
        onDismiss,
        onConfirm = { onConfirm(entered) },
    ) {
        Text(stringResource(R.string.new_link_text, download.filename))
        OutlinedTextField(
            state = link,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.link)) },
            trailingIcon = {
                SymbolButton(R.drawable.ic_content_paste, R.string.paste, onClick = {
                    Clipboard.links(context).firstOrNull()?.let(link::setTextAndPlaceCursorAtEnd)
                })
            },
            lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 4),
            keyboardOptions = linkKeyboard,
        )
    }
}

/** For addresses, which are no words of any language. */
val linkKeyboard = KeyboardOptions(
    capitalization = KeyboardCapitalization.None,
    autoCorrectEnabled = false,
    keyboardType = KeyboardType.Uri,
)

/** [onConfirm] gets null for a start right now. */
@Composable
fun StartDialog(downloads: List<Download>, onDismiss: () -> Unit, onConfirm: (ULong?) -> Unit) {
    val planned = downloads.firstNotNullOfOrNull { it.startAt }
    var time by rememberSaveable {
        mutableStateOf(planned?.toLong() ?: Plans.suggestion(ZonedDateTime.now()).toEpochSecond())
    }
    QuestionDialog(
        title = stringResource(if (planned != null) R.string.change_time else R.string.start_later),
        confirm = stringResource(R.string.start_then),
        dismiss = stringResource(R.string.dismiss),
        onConfirm = { onConfirm(time.toULong()) },
        onDismiss = onDismiss,
    ) {
        downloads.singleOrNull()?.let { Text(it.filename) }
        StartTimeFields(time.toULong(), { time = it.toLong() })
        if (planned != null) TextButton({ onConfirm(null) }) { Text(stringResource(R.string.start_now)) }
    }
}

/** A day and a time, in Unix seconds. */
@Composable
fun StartTimeFields(time: ULong, onTime: (ULong) -> Unit, modifier: Modifier = Modifier) {
    val zone = ZoneId.systemDefault()
    val moment = Instant.ofEpochSecond(time.toLong()).atZone(zone)
    var choosingDay by rememberSaveable { mutableStateOf(false) }
    var choosingTime by rememberSaveable { mutableStateOf(false) }
    fun change(day: LocalDate, clock: LocalTime) = onTime(day.atTime(clock).atZone(zone).toEpochSecond().toULong())
    Column(modifier, Arrangement.spacedBy(4.dp)) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton({ choosingDay = true }) { Text(Moments.day(moment.toLocalDate())) }
            OutlinedButton({ choosingTime = true }) {
                Symbol(R.drawable.ic_schedule, Modifier.size(18.dp))
                Text(Moments.clock(LocalContext.current, moment.toLocalTime()), Modifier.padding(start = 8.dp))
            }
        }
        ExactTimeNote()
    }
    if (choosingDay) {
        DayDialog(
            moment.toLocalDate(),
            onConfirm = {
                choosingDay = false
                change(it, moment.toLocalTime())
            },
            onDismiss = { choosingDay = false },
        )
    }
    if (choosingTime) {
        TimeDialog(
            moment.toLocalTime(),
            onConfirm = {
                choosingTime = false
                change(moment.toLocalDate(), it)
            },
            onDismiss = { choosingTime = false },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DayDialog(day: LocalDate, onConfirm: (LocalDate) -> Unit, onDismiss: () -> Unit) {
    val today = remember { LocalDate.now() }
    // The picker counts in days of UTC.
    fun LocalDate.millis() = atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
    val state = rememberDatePickerState(
        initialSelectedDateMillis = day.millis(),
        yearRange = today.year..today.year + 2,
        selectableDates = remember {
            object : SelectableDates {
                override fun isSelectableDate(utcTimeMillis: Long) = utcTimeMillis >= today.millis()
                override fun isSelectableYear(year: Int) = year >= today.year
            }
        },
    )
    DatePickerDialog(
        onDismissRequest = onDismiss,
        confirmButton = {
            TextButton({
                val chosen = state.selectedDateMillis ?: return@TextButton
                onConfirm(Instant.ofEpochMilli(chosen).atZone(ZoneOffset.UTC).toLocalDate())
            }) { Text(stringResource(R.string.select)) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.dismiss)) } },
    ) { DatePicker(state, showModeToggle = !isWindowLow) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TimeDialog(time: LocalTime, onConfirm: (LocalTime) -> Unit, onDismiss: () -> Unit) {
    val state = rememberTimePickerState(time.hour, time.minute)
    val low = isWindowLow
    var mode by remember { mutableStateOf(if (low) TimePickerDisplayMode.Input else TimePickerDisplayMode.Picker) }
    TimePickerDialog(
        onDismissRequest = onDismiss,
        confirmButton = { TextButton({ onConfirm(LocalTime.of(state.hour, state.minute)) }) { Text(stringResource(R.string.select)) } },
        title = { TimePickerDialogDefaults.Title(mode) },
        modeToggleButton = {
            if (!low) {
                TimePickerDialogDefaults.DisplayModeToggle(
                    onDisplayModeChange = {
                        mode = if (mode == TimePickerDisplayMode.Picker) TimePickerDisplayMode.Input else TimePickerDisplayMode.Picker
                    },
                    displayMode = mode,
                )
            }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.dismiss)) } },
    ) { if (mode == TimePickerDisplayMode.Picker) TimePicker(state) else TimeInput(state) }
}

/** Android wakes apps exactly on time only if the user allows it. */
@Composable
fun ExactTimeNote(modifier: Modifier = Modifier) {
    val context = LocalContext.current
    var exact by remember { mutableStateOf(WakeUp.mayBeExact(context)) }
    LifecycleResumeEffect(Unit) {
        // The user comes back from the settings of the system.
        exact = WakeUp.mayBeExact(context)
        onPauseOrDispose {}
    }
    if (exact || Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
    Column(modifier) {
        Note(stringResource(R.string.not_exact))
        TextButton({
            val page = Intent(ACTION_REQUEST_SCHEDULE_EXACT_ALARM, "package:${context.packageName}".toUri())
            try {
                context.startActivity(page)
            } catch (_: ActivityNotFoundException) {
                context.startActivity(Intent(ACTION_APPLICATION_DETAILS_SETTINGS, page.data))
            }
        }) { Text(stringResource(R.string.allow_exact)) }
    }
}

/** The password never comes back from the engine, so an existing login gets a new one. */
@Composable
fun LoginDialog(host: String, username: String, onDismiss: () -> Unit, onConfirm: suspend (String, String, String) -> Unit) {
    val site = rememberTextFieldState(host)
    val name = rememberTextFieldState(username)
    val password = remember { TextFieldState() }
    FormDialog(
        stringResource(R.string.login),
        stringResource(R.string.save),
        canConfirm = site.text.isNotBlank() && name.text.isNotBlank(),
        onDismiss,
        onConfirm = { onConfirm(site.text.trim().toString(), name.text.trim().toString(), password.text.toString()) },
    ) {
        Text(stringResource(R.string.login_text))
        OutlinedTextField(
            state = site,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.site)) },
            placeholder = { Text("files.example.org") },
            lineLimits = TextFieldLineLimits.SingleLine,
            keyboardOptions = linkKeyboard,
        )
        OutlinedTextField(
            state = name,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.user_name)) },
            lineLimits = TextFieldLineLimits.SingleLine,
            keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false),
        )
        OutlinedSecureTextField(
            state = password,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.password)) },
        )
    }
}

/** What to suggest as the site of a login: the host, with a port if it is not the usual one. */
fun siteOf(link: String): String = link.toUri().run { listOfNotNull(host, port.takeIf { it >= 0 }).joinToString(":") }
