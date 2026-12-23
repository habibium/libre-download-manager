package io.github.habibium.libredownloadmanager.ui

import android.Manifest
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.PackageManager
import android.content.res.Resources
import android.net.Uri
import android.os.Build
import android.view.textclassifier.TextClassifier
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.triStateToggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TriStateCheckbox
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.Checksum
import io.github.habibium.libredownloadmanager.FileTree
import io.github.habibium.libredownloadmanager.Format
import io.github.habibium.libredownloadmanager.Links
import io.github.habibium.libredownloadmanager.LocalNetwork
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.Space
import io.github.habibium.libredownloadmanager.SpeedLimit
import io.github.habibium.libredownloadmanager.TorrentFiles
import io.github.habibium.libredownloadmanager.TorrentSource
import io.github.habibium.libredownloadmanager.asLong
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.Priority
import io.github.habibium.libredownloadmanager.engine.TorrentPreview
import io.github.habibium.libredownloadmanager.inspect
import io.github.habibium.libredownloadmanager.reason
import java.io.IOException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.launch

/** What another app has handed over, or nothing. */
class Offer(val links: List<String> = emptyList(), val torrents: List<TorrentSource.File> = emptyList()) {
    val isEmpty get() = links.isEmpty() && torrents.isEmpty()

    operator fun plus(other: Offer) = Offer((links + other.links).distinct(), torrents + other.torrents)
}

/** A torrent in the form, and what is known about it. */
@Stable
private class TorrentEntry(val source: TorrentSource) {
    var preview by mutableStateOf<TorrentPreview?>(null)
    var problem by mutableStateOf<String?>(null)

    /** Null means all files. */
    var chosen by mutableStateOf<Set<UInt>?>(null)

    val size: Long
        get() = preview?.let { known -> known.files.sumOf { if (chosen?.contains(it.index) != false) it.size.asLong() else 0 } } ?: 0

    /** For the engine. */
    val files: List<UInt>? get() = chosen?.sorted()

    suspend fun inspect(app: App) {
        if (preview != null) return
        problem = null
        try {
            preview = app.downloads.engine().inspect(source)
        } catch (error: EngineException) {
            problem = error.reason
        }
    }
}

/** Asks for new downloads. [onAdded] tells how many there are and which one is the newest. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddSheet(app: App, offer: Offer, onAdded: (count: Int, newest: ULong) -> Unit, onDismiss: () -> Unit) {
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    val torrents = remember { mutableStateListOf<TorrentEntry>().apply { addAll(offer.torrents.map(::TorrentEntry)) } }
    val linked = remember { mutableStateMapOf<String, TorrentEntry>() }
    val text = rememberTextFieldState(offer.links.joinToString("\n"))
    var choosing by remember { mutableStateOf<TorrentEntry?>(null) }
    fun hide(then: () -> Unit) {
        scope.launch { sheet.hide() }.invokeOnCompletion { then() }
    }
    val low = isWindowLow
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheet,
        sheetMaxWidth = 640.dp,
        dragHandle = if (low) null else ({ BottomSheetDefaults.DragHandle() }),
    ) {
        val entry = choosing
        // The form keeps what was typed while the files are chosen.
        val form = rememberSaveableStateHolder()
        if (entry != null) {
            ChooseFiles(app, entry, onDone = { choosing = null })
        } else {
            form.SaveableStateProvider("form") {
                AddForm(
                    app,
                    low,
                    text,
                    fromApp = !offer.isEmpty,
                    torrents,
                    linked,
                    onChoose = { choosing = it },
                    onAdded = { count, newest -> hide { onAdded(count, newest) } },
                    onCancel = { hide(onDismiss) },
                )
            }
        }
    }
}

@Composable
private fun ColumnScope.AddForm(
    app: App,
    low: Boolean,
    text: TextFieldState,
    fromApp: Boolean,
    torrents: MutableList<TorrentEntry>,
    linked: MutableMap<String, TorrentEntry>,
    onChoose: (TorrentEntry) -> Unit,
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

    val name = rememberTextFieldState()
    val checksum = rememberTextFieldState()
    val mirrors = rememberTextFieldState()
    val limit = rememberTextFieldState(SpeedLimit.format(SpeedLimit.DEFAULT))
    var directory by rememberSaveable { mutableStateOf<String?>(null) }
    var priority by rememberSaveable { mutableStateOf(Priority.NORMAL) }
    var connections by rememberSaveable { mutableStateOf<Int?>(null) }
    var limited by rememberSaveable { mutableStateOf(false) }
    var paused by rememberSaveable { mutableStateOf(false) }
    var error by rememberSaveable { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val entered = Links.lines(text.text.toString())
    // A name, a checksum and mirrors belong to one file.
    val single = entered.size == 1 && torrents.isEmpty() && !Links.isTorrent(entered[0])
    val sum = checksum.text.trim().toString()
    val sumValid = sum.isEmpty() || Checksum.parse(sum) != null
    val otherAddresses = Links.lines(mirrors.text.toString())
    val mirrorsValid = otherAddresses.all(Links::isWebLink)
    val limitValid = !limited || SpeedLimit.parse(limit.text.toString()) != null

    LaunchedEffect(Unit) {
        if (text.text.isEmpty() && torrents.isEmpty()) {
            Clipboard.suggestion(context)?.let { found ->
                // Typing replaces the suggestion.
                text.edit {
                    append(found.joinToString("\n"))
                    selection = TextRange(0, length)
                }
            }
        }
    }
    for (entry in torrents) LaunchedEffect(entry) { entry.inspect(app) }

    fun addTorrent(uri: Uri) = scope.launch {
        try {
            torrents += TorrentEntry(TorrentFiles.read(context, uri))
            error = null
        } catch (_: IOException) {
            error = resources.getString(R.string.no_torrent)
        }
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { it.forEach(::addTorrent) }

    fun request(link: String) = AddRequest(
        url = link,
        directory = directory,
        filename = name.text.trim().toString().takeIf { single && it.isNotEmpty() },
        connections = connections?.toUInt(),
        speedLimit = if (limited) SpeedLimit.parse(limit.text.toString()) ?: 0uL else 0uL,
        startPaused = paused,
        priority = priority,
        checksum = if (single) Checksum.parse(sum) else null,
        mirrors = if (single) otherAddresses else emptyList(),
        files = linked[link]?.files,
    )

    suspend fun submit() {
        var blocked = LocalNetwork.blocked(context, entered)
        if (blocked.isNotEmpty()) {
            if (!explainLocalNetwork(LocalNetwork.hostOf(blocked.first()).orEmpty())) return
            if (requestPermission(LocalNetwork.PERMISSION)) blocked = emptyList()
        }
        val count = entered.size + torrents.size
        val failures = blocked.mapTo(mutableListOf()) { it to resources.getString(R.string.local_blocked) }
        var newest: ULong? = null
        for (link in entered - blocked) {
            try {
                newest = app.downloads.add(request(link))
            } catch (exception: EngineException) {
                failures += link to exception.reason
            }
        }
        val badLinks = failures.map { it.first }
        for (entry in torrents.toList()) {
            val source = entry.source as? TorrentSource.File ?: continue
            try {
                newest = app.downloads.add(request("").copy(torrent = source.base64, files = entry.files))
                torrents -= entry
            } catch (exception: EngineException) {
                failures += source.name to exception.reason
            }
        }
        if (newest != null) askForNotifications(app, requestPermission)
        if (failures.isEmpty() && newest != null) {
            onAdded(count, newest)
        } else {
            text.setTextAndPlaceCursorAtEnd(badLinks.joinToString("\n"))
            error = describeFailures(resources, count, failures)
        }
    }

    val buttons = @Composable { modifier: Modifier ->
        FormButtons(
            busy,
            enabled = (entered.isNotEmpty() || torrents.isNotEmpty()) && limitValid && (!single || sumValid && mirrorsValid),
            onAdd = {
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
            onCancel,
            modifier.padding(vertical = 16.dp),
        )
    }

    if (!low) FormTitle(Modifier.padding(horizontal = 24.dp))
    Column(
        Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 24.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        if (low) FormTitle(Modifier.padding(top = 16.dp))
        LinksField(text, error, enabled = !busy, focused = !fromApp)
        for (entry in torrents) TorrentCard(entry, onChoose = { onChoose(entry) }, onRemove = { torrents -= entry })
        for (link in entered.filter(Links::isTorrent).take(MAX_CARDS)) {
            val entry = linked.getOrPut(link) { TorrentEntry(TorrentSource.Link(link)) }
            TorrentCard(entry, onChoose = { onChoose(entry) }, onRemove = null)
        }
        OutlinedButton({ picker.launch(TORRENT_TYPES) }, enabled = !busy) {
            Symbol(R.drawable.ic_hub, Modifier.size(18.dp))
            Text(stringResource(R.string.pick_torrent), Modifier.padding(start = 8.dp))
        }
        val size = torrents.sumOf { it.size } + entered.sumOf { linked[it]?.size ?: 0 }
        val free = remember(size) { Space.free() }
        if (size > free) {
            Text(
                stringResource(R.string.too_large, Format.size(size), Format.size(free)).keepUnits(),
                color = MaterialTheme.colorScheme.error,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
        if (settings != null) {
            FolderRow(directory ?: settings.downloadDir, enabled = !busy) { directory = it }
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(stringResource(R.string.priority), style = MaterialTheme.typography.titleSmall)
                Choices(priorityChoices(), priority, { priority = it })
            }
            MoreOptions {
                if (single) {
                    OutlinedTextField(
                        state = name,
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text(stringResource(R.string.file_name)) },
                        supportingText = { Text(stringResource(R.string.file_name_text)) },
                        lineLimits = TextFieldLineLimits.SingleLine,
                    )
                    OutlinedTextField(
                        state = checksum,
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text(stringResource(R.string.checksum)) },
                        isError = !sumValid,
                        supportingText = { Text(stringResource(if (sumValid) R.string.checksum_text else R.string.checksum_invalid)) },
                        lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 4),
                        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
                    )
                    OutlinedTextField(
                        state = mirrors,
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text(stringResource(R.string.mirrors)) },
                        isError = !mirrorsValid,
                        supportingText = { Text(stringResource(if (mirrorsValid) R.string.mirrors_text else R.string.mirrors_invalid)) },
                        lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 4),
                        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
                    )
                }
                if (entered.any { !Links.isTorrent(it) }) {
                    NumberRow(
                        title = stringResource(R.string.connections),
                        text = null,
                        value = connections ?: settings.connections.toInt(),
                        range = 1..MAX_CONNECTIONS,
                        onChange = { connections = it },
                    )
                }
                SwitchRow(stringResource(R.string.limit_speed), null, limited, { limited = it })
                if (limited) SpeedField(limit, showError = true, Modifier.padding(horizontal = 16.dp))
                SwitchRow(stringResource(R.string.start_paused), stringResource(R.string.start_paused_text), paused, { paused = it })
            }
        }
        if (low) buttons(Modifier)
    }
    if (!low) buttons(Modifier.padding(horizontal = 24.dp))
}

@Composable
private fun FormTitle(modifier: Modifier) = Text(
    stringResource(R.string.add_download),
    modifier.padding(bottom = 16.dp).semantics { heading() },
    style = MaterialTheme.typography.titleLarge,
)

@Composable
private fun FormButtons(busy: Boolean, enabled: Boolean, onAdd: () -> Unit, onCancel: () -> Unit, modifier: Modifier) = Row(
    modifier.fillMaxWidth(),
    Arrangement.spacedBy(8.dp, Alignment.End),
    Alignment.CenterVertically,
) {
    TextButton(onCancel) { Text(stringResource(R.string.dismiss)) }
    val adding = stringResource(R.string.add)
    Button(onAdd, enabled = enabled && !busy) {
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

private const val MAX_CARDS = 5
private val TORRENT_TYPES = arrayOf("application/x-bittorrent", "application/octet-stream")

/** A torrent with its size, and the way to its files. */
@Composable
private fun TorrentCard(entry: TorrentEntry, onChoose: () -> Unit, onRemove: (() -> Unit)?) {
    val preview = entry.preview
    val name = preview?.name ?: when (val source = entry.source) {
        is TorrentSource.File -> source.name
        is TorrentSource.Link -> Links.torrentName(source.link) ?: stringResource(R.string.torrent)
    }
    Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainerHighest) {
        Column(Modifier.fillMaxWidth().padding(start = 16.dp, top = 12.dp, end = 4.dp, bottom = 4.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Symbol(R.drawable.ic_hub)
                Column(Modifier.weight(1f)) {
                    Text(name, style = MaterialTheme.typography.titleSmall.asName())
                    val text = entry.problem ?: preview?.let {
                        pluralStringResource(
                            R.plurals.files_chosen,
                            it.files.size,
                            entry.chosen?.size ?: it.files.size,
                            it.files.size,
                            Format.size(entry.size),
                        )
                    }
                    if (text != null) {
                        Text(
                            text.keepUnits(),
                            style = MaterialTheme.typography.bodySmall,
                            color = if (entry.problem != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                if (onRemove != null) SymbolButton(R.drawable.ic_close, R.string.remove, onRemove)
            }
            TextButton(onChoose, Modifier.align(Alignment.End)) { Text(stringResource(R.string.choose_files)) }
        }
    }
}

/** The files of a torrent with check boxes, in place of the form. */
@Composable
private fun ColumnScope.ChooseFiles(app: App, entry: TorrentEntry, onDone: () -> Unit) {
    val preview = entry.preview
    BackHandler(onBack = onDone)
    LaunchedEffect(entry) { entry.inspect(app) }
    Row(Modifier.padding(start = 8.dp, end = 24.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        SymbolButton(R.drawable.ic_arrow_back, R.string.back, onDone)
        Text(
            stringResource(R.string.choose_files),
            Modifier.padding(start = 8.dp).semantics { heading() },
            style = MaterialTheme.typography.titleLarge,
        )
    }
    if (preview == null) {
        val problem = entry.problem
        Column(Modifier.padding(24.dp).fillMaxWidth(), Arrangement.spacedBy(16.dp)) {
            if (problem == null) LinearProgressIndicator(Modifier.fillMaxWidth())
            Text(problem ?: stringResource(R.string.files_fetching), style = MaterialTheme.typography.bodyLarge)
            Button(onDone, Modifier.align(Alignment.End)) { Text(stringResource(R.string.back)) }
        }
        return
    }
    val tree = remember(preview) { FileTree(preview.files) }
    val all = remember(preview) { preview.files.mapTo(HashSet()) { it.index } }
    val chosen = entry.chosen ?: all
    var open by remember { mutableStateOf(if (all.size <= 20) tree.folders.mapTo(HashSet()) { it.path } else emptySet<String>()) }
    val rows = remember(tree, open) { tree.rows(open) }
    val count = pluralStringResource(R.plurals.files_chosen, all.size, chosen.size, all.size, Format.size(tree.size(chosen)))
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp, end = 24.dp).heightIn(min = 48.dp)
            .triStateToggleable(
                when (chosen.size) {
                    all.size -> ToggleableState.On
                    0 -> ToggleableState.Off
                    else -> ToggleableState.Indeterminate
                },
                role = Role.Checkbox,
            ) { entry.chosen = if (chosen.size == all.size) emptySet() else null },
        Arrangement.spacedBy(16.dp),
        Alignment.CenterVertically,
    ) {
        TriStateCheckbox(
            when (chosen.size) {
                all.size -> ToggleableState.On
                0 -> ToggleableState.Off
                else -> ToggleableState.Indeterminate
            },
            onClick = null,
            Modifier.padding(start = 16.dp),
        )
        Text(count.keepUnits(), style = MaterialTheme.typography.titleSmall)
    }
    HorizontalDivider(Modifier.padding(horizontal = 24.dp))
    LazyColumn(Modifier.weight(1f, fill = false).padding(horizontal = 12.dp)) {
        items(rows, key = { it.path }) { node ->
            FileRow(
                node,
                node.choice(chosen),
                open = node.path in open,
                showProgress = false,
                onChoose = { choose -> entry.chosen = if (choose) chosen + node.indexes else chosen - node.indexes.toSet() },
                onOpen = { open = if (node.path in open) open - node.path else open + node.path },
            )
        }
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 16.dp), Arrangement.End) {
        Button(onDone, enabled = chosen.isNotEmpty()) { Text(stringResource(R.string.done)) }
    }
}

@Composable
private fun FolderRow(directory: String, enabled: Boolean, onDirectory: (String) -> Unit) {
    var choosing by rememberSaveable { mutableStateOf(false) }
    Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainerHighest) {
        TextRow(
            stringResource(R.string.folder),
            folderName(directory),
            Modifier.clickable(enabled) { choosing = true },
        ) { Symbol(R.drawable.ic_folder) }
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

@Composable
private fun MoreOptions(content: @Composable ColumnScope.() -> Unit) {
    var open by rememberSaveable { mutableStateOf(false) }
    Column {
        TextButton({ open = !open }) {
            Symbol(if (open) R.drawable.ic_expand_less else R.drawable.ic_expand_more, Modifier.size(20.dp))
            Text(
                stringResource(if (open) R.string.fewer_settings else R.string.more_settings),
                Modifier.padding(start = 8.dp),
            )
        }
        AnimatedVisibility(open) { Column(content = content) }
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

/** Names the links only if there is more than one it could be about. */
fun describeFailures(resources: Resources, total: Int, failures: List<Pair<String, String>>): String {
    val shown = 3
    if (total == 1) return failures.singleOrNull()?.second.orEmpty()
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
