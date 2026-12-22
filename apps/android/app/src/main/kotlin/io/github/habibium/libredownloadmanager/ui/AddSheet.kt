package io.github.habibium.libredownloadmanager.ui

import android.Manifest
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.PackageManager
import android.content.res.Resources
import android.os.Build
import android.view.textclassifier.TextClassifier
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.Links
import io.github.habibium.libredownloadmanager.LocalNetwork
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.SpeedLimit
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.reason
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.launch

/** Asks for new downloads. [onAdded] tells how many there are and which one is the newest. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddSheet(app: App, links: List<String>, onAdded: (count: Int, newest: ULong) -> Unit, onDismiss: () -> Unit) {
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    fun hide(then: () -> Unit) {
        scope.launch { sheet.hide() }.invokeOnCompletion { then() }
    }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheet) {
        AddForm(app, links, onAdded = { count, newest -> hide { onAdded(count, newest) } }, onCancel = { hide(onDismiss) })
    }
}

@Composable
private fun ColumnScope.AddForm(
    app: App,
    links: List<String>,
    onAdded: (Int, ULong) -> Unit,
    onCancel: () -> Unit,
) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    val requestPermission = rememberPermissionRequest()
    val explainLocalNetwork = rememberLocalNetworkQuestion()
    val current by app.downloads.settings.collectAsState()
    val settings = current

    val text = rememberTextFieldState(links.joinToString("\n"))
    val name = rememberTextFieldState()
    var directory by rememberSaveable { mutableStateOf<String?>(null) }
    var connections by rememberSaveable { mutableStateOf<Int?>(null) }
    var limited by rememberSaveable { mutableStateOf(false) }
    val limit = rememberTextFieldState(SpeedLimit.format(SpeedLimit.DEFAULT))
    var paused by rememberSaveable { mutableStateOf(false) }
    var error by rememberSaveable { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val entered = Links.lines(text.text.toString())

    LaunchedEffect(Unit) {
        if (text.text.isEmpty()) {
            Clipboard.suggestion(context)?.let { found ->
                // Typing replaces the suggestion.
                text.edit {
                    append(found.joinToString("\n"))
                    selection = TextRange(0, length)
                }
            }
        }
    }

    fun request(link: String) = AddRequest(
        url = link,
        directory = directory,
        filename = name.text.trim().toString().takeIf { entered.size == 1 && it.isNotEmpty() },
        connections = connections?.toUInt(),
        speedLimit = if (limited) SpeedLimit.parse(limit.text.toString()) ?: 0uL else 0uL,
        startPaused = paused,
    )

    suspend fun submit() {
        var blocked = LocalNetwork.blocked(context, entered)
        if (blocked.isNotEmpty()) {
            if (!explainLocalNetwork(LocalNetwork.hostOf(blocked.first()).orEmpty())) return
            if (requestPermission(LocalNetwork.PERMISSION)) blocked = emptyList()
        }
        val requests = (entered - blocked).map(::request)
        val failures = blocked.mapTo(mutableListOf()) { it to resources.getString(R.string.local_blocked) }
        var newest: ULong? = null
        for (request in requests) {
            try {
                newest = app.downloads.add(request)
            } catch (exception: EngineException) {
                failures += request.url to exception.reason
            }
        }
        if (newest != null) askForNotifications(app, requestPermission)
        if (failures.isEmpty() && newest != null) {
            onAdded(entered.size, newest)
        } else {
            text.setTextAndPlaceCursorAtEnd(failures.joinToString("\n") { it.first })
            error = describeFailures(resources, entered.size, failures)
        }
    }

    Text(
        stringResource(R.string.add_download),
        Modifier.padding(horizontal = 24.dp).padding(bottom = 16.dp).semantics { heading() },
        style = MaterialTheme.typography.titleLarge,
    )
    Column(
        Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 24.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        LinksField(text, error, enabled = !busy, focused = links.isEmpty())
        // One name cannot fit several files.
        if (entered.size <= 1) {
            OutlinedTextField(
                state = name,
                modifier = Modifier.fillMaxWidth(),
                enabled = !busy,
                label = { Text(stringResource(R.string.file_name)) },
                lineLimits = TextFieldLineLimits.SingleLine,
            )
        }
        if (settings != null) {
            Options(
                enabled = !busy,
                directory = directory ?: settings.downloadDir,
                onDirectory = { directory = it },
                connections = connections ?: settings.connections.toInt(),
                onConnections = { connections = it },
                limited = limited,
                onLimited = { limited = it },
                limit = limit,
                paused = paused,
                onPaused = { paused = it },
            )
        }
    }
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 16.dp),
        Arrangement.spacedBy(8.dp, Alignment.End),
        Alignment.CenterVertically,
    ) {
        TextButton(onCancel) { Text(stringResource(R.string.dismiss)) }
        val adding = stringResource(R.string.add)
        Button(
            onClick = {
                error = null
                busy = true
                scope.launch {
                    try {
                        submit()
                    } finally {
                        busy = false
                    }
                }
            },
            enabled = entered.isNotEmpty() && !busy && (!limited || SpeedLimit.parse(limit.text.toString()) != null),
        ) {
            if (busy) {
                CircularProgressIndicator(
                    Modifier.size(20.dp).semantics { contentDescription = adding },
                    strokeWidth = 2.dp,
                )
            } else {
                Text(adding)
            }
        }
    }
}

@Composable
private fun LinksField(text: TextFieldState, error: String?, enabled: Boolean, focused: Boolean) {
    val context = LocalContext.current
    val focus = remember { FocusRequester() }
    var nothingToPaste by remember { mutableStateOf(false) }
    val problem = error ?: stringResource(R.string.nothing_to_paste).takeIf { nothingToPaste && text.text.isEmpty() }
    if (focused) LaunchedEffect(Unit) { focus.requestFocus() }
    OutlinedTextField(
        state = text,
        modifier = Modifier.fillMaxWidth().focusRequester(focus),
        enabled = enabled,
        label = { Text(stringResource(R.string.links)) },
        isError = problem != null,
        supportingText = {
            Text(
                problem ?: stringResource(R.string.links_hint),
                if (problem != null) Modifier.semantics { liveRegion = LiveRegionMode.Polite } else Modifier,
            )
        },
        trailingIcon = {
            if (text.text.isEmpty()) {
                SymbolButton(R.drawable.ic_content_paste, R.string.paste, onClick = {
                    val found = Clipboard.links(context)
                    nothingToPaste = found.isEmpty()
                    text.setTextAndPlaceCursorAtEnd(found.joinToString("\n"))
                })
            } else {
                SymbolButton(R.drawable.ic_close, R.string.clear_text, onClick = { text.clearText() })
            }
        },
        lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 6),
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = false,
            keyboardType = KeyboardType.Uri,
        ),
    )
}

@Composable
private fun Options(
    enabled: Boolean,
    directory: String,
    onDirectory: (String) -> Unit,
    connections: Int,
    onConnections: (Int) -> Unit,
    limited: Boolean,
    onLimited: (Boolean) -> Unit,
    limit: TextFieldState,
    paused: Boolean,
    onPaused: (Boolean) -> Unit,
) {
    var open by rememberSaveable { mutableStateOf(false) }
    var choosing by rememberSaveable { mutableStateOf(false) }
    Column {
        TextButton({ open = !open }) {
            Symbol(if (open) R.drawable.ic_expand_less else R.drawable.ic_expand_more, Modifier.size(20.dp))
            Text(
                stringResource(if (open) R.string.fewer_settings else R.string.more_settings),
                Modifier.padding(start = 8.dp),
            )
        }
        AnimatedVisibility(open) {
            Column {
                TextRow(
                    stringResource(R.string.folder),
                    folderName(directory),
                    Modifier.clickable(enabled) { choosing = true },
                ) { Symbol(R.drawable.ic_folder) }
                NumberRow(
                    title = stringResource(R.string.connections),
                    text = null,
                    value = connections,
                    range = 1..MAX_CONNECTIONS,
                    onChange = onConnections,
                )
                SwitchRow(stringResource(R.string.limit_speed), null, limited, onLimited)
                if (limited) SpeedField(limit, showError = true, Modifier.padding(horizontal = 16.dp))
                SwitchRow(
                    stringResource(R.string.start_paused),
                    stringResource(R.string.start_paused_text),
                    paused,
                    onPaused,
                )
            }
        }
    }
    if (choosing) {
        FolderDialog(
            directory,
            onConfirm = {
                choosing = false
                onDirectory(it)
            },
            onDismiss = { choosing = false },
        )
    }
}

/** Names the links only if there is more than one it could be about. */
fun describeFailures(resources: Resources, total: Int, failures: List<Pair<String, String>>): String {
    val shown = 3
    if (total == 1) return failures.single().second
    val lines = mutableListOf(resources.getString(R.string.not_added, failures.size, total))
    failures.take(shown).mapTo(lines) { (link, message) -> "$link: $message" }
    if (failures.size > shown) lines += resources.getString(R.string.and_more, failures.size - shown)
    return lines.joinToString("\n")
}

private object Clipboard {
    fun links(context: Context): List<String> {
        val clip = context.getSystemService(ClipboardManager::class.java).primaryClip ?: return emptyList()
        val texts = (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).coerceToText(context) }
        return Links.find(texts.joinToString("\n"))
    }

    /** Android tells the user when an app reads the clipboard, so this happens only for something that looks like a link. */
    fun suggestion(context: Context): List<String>? {
        val clipboard = context.getSystemService(ClipboardManager::class.java)
        val description = clipboard.primaryClipDescription ?: return null
        if (!description.hasMimeType("text/*")) return null
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            val classified = description.classificationStatus == ClipDescription.CLASSIFICATION_COMPLETE
            if (!classified || description.getConfidenceScore(TextClassifier.TYPE_URL) < 0.5f) return null
        }
        val item = clipboard.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0) ?: return null
        return Links.only(item.coerceToText(context).toString())
    }
}

/** Asks once, when there is a first download to report on. */
private suspend fun askForNotifications(app: App, request: suspend (String) -> Boolean) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || app.preferences.askedForNotifications) return
    if (app.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) return
    app.preferences.askedForNotifications = true
    request(Manifest.permission.POST_NOTIFICATIONS)
}

/** Android's own question speaks of nearby devices, which nobody would connect with a download. */
@Composable
private fun rememberLocalNetworkQuestion(): suspend (host: String) -> Boolean {
    var question by remember { mutableStateOf<Pair<String, CompletableDeferred<Boolean>>?>(null) }
    question?.let { (host, answer) ->
        ConfirmDialog(
            title = stringResource(R.string.local_title),
            text = stringResource(R.string.local_text, host),
            confirm = stringResource(R.string.go_on),
            dismiss = stringResource(R.string.dismiss),
            onConfirm = { answer.complete(true) },
            onDismiss = { answer.complete(false) },
        )
    }
    return { host ->
        val answer = CompletableDeferred<Boolean>()
        question = host to answer
        try {
            answer.await()
        } finally {
            question = null
        }
    }
}

@Composable
fun rememberPermissionRequest(): suspend (String) -> Boolean {
    var answer by remember { mutableStateOf<CompletableDeferred<Boolean>?>(null) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        answer?.complete(granted)
    }
    return { permission ->
        val granted = CompletableDeferred<Boolean>()
        answer = granted
        launcher.launch(permission)
        granted.await()
    }
}
