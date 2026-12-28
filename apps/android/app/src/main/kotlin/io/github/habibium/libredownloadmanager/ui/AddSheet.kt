package io.github.habibium.libredownloadmanager.ui

import android.Manifest
import android.content.pm.PackageManager
import android.content.res.Resources
import android.net.Uri
import android.os.Build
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
import androidx.compose.material3.FilledTonalButton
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
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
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
import io.github.habibium.libredownloadmanager.AddForm
import io.github.habibium.libredownloadmanager.Adder
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.Clipboard
import io.github.habibium.libredownloadmanager.FileTree
import io.github.habibium.libredownloadmanager.Format
import io.github.habibium.libredownloadmanager.Links
import io.github.habibium.libredownloadmanager.LocalNetwork
import io.github.habibium.libredownloadmanager.Moments
import io.github.habibium.libredownloadmanager.Offer
import io.github.habibium.libredownloadmanager.Plans
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.Space
import io.github.habibium.libredownloadmanager.TorrentEntry
import io.github.habibium.libredownloadmanager.TorrentFiles
import io.github.habibium.libredownloadmanager.TorrentSource
import io.github.habibium.libredownloadmanager.VideoDraft
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.Link
import io.github.habibium.libredownloadmanager.engine.Settings
import io.github.habibium.libredownloadmanager.inspect
import io.github.habibium.libredownloadmanager.reason
import io.github.habibium.libredownloadmanager.title
import java.io.IOException
import java.time.ZonedDateTime
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/** What the sheet shows in place of the form. */
private sealed interface Detour {
    class Files(val entry: TorrentEntry) : Detour
    data object Links : Detour
    class Subtitles(val video: VideoDraft) : Detour
    class Entries(val video: VideoDraft) : Detour
}

/**
 * Asks for new downloads. [onDone] tells how many there are and which one is the newest, or which one was in the list
 * already if there are none.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddSheet(app: App, offer: Offer, onDone: (count: Int, id: ULong?) -> Unit, onDismiss: () -> Unit) {
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    val text = rememberTextFieldState(offer.links.joinToString("\n"))
    val downloads = app.downloads
    val form = remember { AddForm(downloads::engine, downloads::add, downloads.settings, text, offer) { downloads.fetchesVideos } }
    var detour by remember { mutableStateOf<Detour?>(null) }
    fun hide(then: () -> Unit) {
        scope.launch { sheet.hide() }.invokeOnCompletion { then() }
    }
    LaunchedEffect(form) {
        snapshotFlow { text.text.toString() }.collectLatest {
            form.guess()
            if (form.isRead) return@collectLatest
            // Turns typing into one question.
            delay(300.milliseconds)
            form.read()
        }
    }
    KnownDialog(form.adder)
    val low = isWindowLow
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheet,
        sheetMaxWidth = 640.dp,
        dragHandle = if (low) null else ({ BottomSheetDefaults.DragHandle() }),
    ) {
        // The form keeps its place meanwhile.
        val saved = rememberSaveableStateHolder()
        when (val other = detour) {
            is Detour.Files -> ChooseFiles(app, other.entry, onDone = { detour = null })
            Detour.Links -> LinkList(form.links, onDone = { detour = null })
            is Detour.Subtitles -> SubtitleList(other.video, onDone = { detour = null })
            is Detour.Entries -> EntryList(other.video, onDone = { detour = null })
            null -> saved.SaveableStateProvider("form") {
                AddFields(
                    app,
                    form,
                    low,
                    fromApp = !offer.isEmpty,
                    onDetour = { detour = it },
                    onDone = { count, id -> hide { onDone(count, id) } },
                    onCancel = { hide(onDismiss) },
                )
            }
        }
    }
}

@Composable
private fun ColumnScope.AddFields(
    app: App,
    form: AddForm,
    low: Boolean,
    fromApp: Boolean,
    onDetour: (Detour) -> Unit,
    onDone: (Int, ULong?) -> Unit,
    onCancel: () -> Unit,
) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    val requestPermission = rememberPermissionRequest()
    val explainLocalNetwork = rememberLocalNetworkQuestion()
    val current by app.downloads.settings.collectAsState()
    val settings = current
    var error by rememberSaveable { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        if (form.text.text.isEmpty() && form.torrentFiles.isEmpty()) {
            Clipboard.suggestion(context, app.preferences)?.let { found ->
                // Typing replaces the suggestion.
                form.text.edit {
                    append(found.joinToString("\n"))
                    selection = TextRange(0, length)
                }
            }
        }
    }
    for (entry in form.torrentFiles) LaunchedEffect(entry) { entry.inspect(app.downloads::engine) }
    val video = form.video
    // Not again after a detour.
    if (video != null) LaunchedEffect(video, video.attempt) { if (video.preview == null) video.look() }

    fun addTorrent(uri: Uri) = scope.launch {
        try {
            form.torrentFiles += TorrentEntry(TorrentFiles.read(context, uri))
            error = null
        } catch (_: IOException) {
            error = resources.getString(R.string.no_torrent)
        }
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { it.forEach(::addTorrent) }

    /** Those that Android keeps out of reach, or null if the user does not want to be asked. */
    suspend fun blocked(links: List<String>): Map<String, String>? {
        val blocked = LocalNetwork.blocked(context, links)
        if (blocked.isEmpty()) return emptyMap()
        if (!explainLocalNetwork(LocalNetwork.hostOf(blocked.first()).orEmpty())) return null
        if (requestPermission(LocalNetwork.PERMISSION)) return emptyMap()
        return blocked.associateWith { resources.getString(R.string.local_blocked) }
    }

    fun run(action: suspend () -> Unit) {
        error = null
        busy = true
        scope.launch {
            try {
                action()
            } finally {
                busy = false
            }
        }
    }

    fun submit() = run {
        val outcome = form.submit(::blocked) ?: return@run
        if (outcome.added.isNotEmpty()) askForNotifications(app, requestPermission)
        if (outcome.failures.isEmpty()) {
            onDone(outcome.added.size, outcome.added.lastOrNull() ?: outcome.known)
        } else {
            error = describeFailures(resources, outcome.total, outcome.failures.map { it.item.name to it.reason })
        }
    }

    val buttons = @Composable { modifier: Modifier ->
        FormButtons(busy, form.adder.progress, form.canSubmit, ::submit, onCancel, modifier.padding(vertical = 16.dp))
    }

    if (!low) FormTitle(Modifier.padding(horizontal = 24.dp))
    Column(
        Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 24.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        if (low) FormTitle(Modifier.padding(top = 16.dp))
        LinksField(form.text, error, enabled = !busy, focused = !fromApp)
        AwaitedCard(app, form, busy) { id ->
            run {
                try {
                    app.downloads.renew(id, form.links.single().url)
                    onDone(1, id)
                } catch (failure: EngineException) {
                    error = failure.reason
                }
            }
        }
        LinkSummary(form, onShow = { onDetour(Detour.Links) })
        if (form.canLookForVideo) {
            FilledTonalButton(form::lookForVideo) {
                Symbol(R.drawable.ic_movie, Modifier.size(18.dp))
                Text(stringResource(R.string.look_for_video), Modifier.padding(start = 8.dp))
            }
        }
        if (video != null) {
            VideoCard(
                video,
                canBeAdded = !form.waitsForVideo,
                onSubtitles = { onDetour(Detour.Subtitles(video)) },
                onEntries = { onDetour(Detour.Entries(video)) },
            )
        }
        for (entry in form.torrentFiles) {
            TorrentCard(entry, onChoose = { onDetour(Detour.Files(entry)) }, onRemove = { form.torrentFiles -= entry })
        }
        for (link in form.torrentLinks.take(MAX_CARDS)) {
            val entry = form.torrentOf(link)
            TorrentCard(entry, onChoose = { onDetour(Detour.Files(entry)) }, onRemove = null)
        }
        if (video == null) {
            OutlinedButton({ picker.launch(TORRENT_TYPES) }, enabled = !busy) {
                Symbol(R.drawable.ic_hub, Modifier.size(18.dp))
                Text(stringResource(R.string.pick_torrent), Modifier.padding(start = 8.dp))
            }
        }
        val size = form.torrentSize
        val free = remember(size) { Space.free() }
        if (size > free) {
            Text(
                stringResource(R.string.too_large, Format.size(size), Format.size(free)).keepUnits(),
                color = MaterialTheme.colorScheme.error,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
        if (settings != null) {
            val place = when (val place = form.place(settings)) {
                is AddForm.Place.Of -> stringResource(R.string.into_folder, place.folder)
                is AddForm.Place.New -> stringResource(R.string.into_new_folder, place.folder)
                AddForm.Place.ByCategory -> stringResource(R.string.into_categories)
                null -> null
            }
            FolderRow(form.directory ?: settings.downloadDir, place, enabled = !busy) { form.directory = it }
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(stringResource(R.string.priority), style = MaterialTheme.typography.titleSmall)
                Choices(priorityChoices(), form.priority, { form.priority = it })
            }
            MoreOptions { Options(app, form, settings) }
        }
        if (low) buttons(Modifier)
    }
    if (!low) buttons(Modifier.padding(horizontal = 24.dp))
}

@Composable
private fun Options(app: App, form: AddForm, settings: Settings) {
    val status by app.downloads.status.collectAsState()
    if (form.takesName) {
        OutlinedTextField(
            state = form.name,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.file_name)) },
            supportingText = {
                Text(stringResource(if (form.isSingleFile) R.string.file_name_text else R.string.video_name_text))
            },
            lineLimits = TextFieldLineLimits.SingleLine,
        )
    }
    if (form.isSingleFile) {
        OutlinedTextField(
            state = form.checksum,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.checksum)) },
            isError = !form.isChecksumValid,
            supportingText = {
                Text(stringResource(if (form.isChecksumValid) R.string.checksum_text else R.string.checksum_invalid))
            },
            lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 4),
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
        )
        OutlinedTextField(
            state = form.mirrors,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.mirrors)) },
            isError = !form.areMirrorsValid,
            supportingText = {
                Text(stringResource(if (form.areMirrorsValid) R.string.mirrors_text else R.string.mirrors_invalid))
            },
            lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 4),
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
        )
    }
    val waitsUntil = status.waitsUntil
    if (waitsUntil != null && !form.startsLater && !form.startsPaused) {
        SwitchRow(
            stringResource(R.string.start_anyway),
            stringResource(R.string.start_anyway_text, Moments.soon(LocalContext.current, waitsUntil.toLong())),
            form.startsAnyway,
            { form.startsAnyway = it },
        )
    }
    SwitchRow(stringResource(R.string.start_later), null, form.startsLater, {
        form.startsLater = it
        if (form.startAt == null) form.startAt = Plans.suggestion(ZonedDateTime.now()).toEpochSecond().toULong()
    })
    val startAt = form.startAt
    if (form.startsLater && startAt != null) {
        StartTimeFields(startAt, { form.startAt = it }, Modifier.padding(horizontal = 16.dp))
    } else {
        SwitchRow(
            stringResource(R.string.start_paused),
            stringResource(R.string.start_paused_text),
            form.startsPaused,
            { form.startsPaused = it },
        )
    }
    if (form.hasFiles || form.count == 0) {
        SwitchRow(
            stringResource(R.string.unpack),
            stringResource(R.string.unpack_text),
            form.unpacks ?: settings.unpack,
            { form.unpacks = it },
        )
        NumberRow(
            title = stringResource(R.string.connections),
            text = null,
            value = form.connections ?: settings.connections.toInt(),
            range = 1..MAX_CONNECTIONS,
            onChange = { form.connections = it },
        )
    }
    SwitchRow(stringResource(R.string.limit_speed), null, form.isLimited, { form.isLimited = it })
    if (form.isLimited) SpeedField(form.limit, showError = true, Modifier.padding(horizontal = 16.dp))
}

/** What a text with several lines or a pattern stands for. */
@Composable
private fun LinkSummary(form: AddForm, onShow: () -> Unit) {
    if (form.links.size > 1) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Symbol(R.drawable.ic_link, Modifier.padding(end = 12.dp))
            Text(
                pluralStringResource(R.plurals.links_count, form.links.size, form.links.size),
                Modifier.weight(1f),
                style = MaterialTheme.typography.titleSmall,
            )
            TextButton(onShow) { Text(stringResource(R.string.show_links)) }
        }
        val videos = form.videoCount
        if (videos > 0) Note(pluralStringResource(R.plurals.videos_as_settings, videos, videos))
    }
    val left = form.unreadableLines
    if (left > 0) Note(pluralStringResource(R.plurals.lines_without_link, left, left))
}

/** The links that a pattern makes or a long list holds, in place of the form. */
@Composable
private fun ColumnScope.LinkList(links: List<Link>, onDone: () -> Unit) {
    BackHandler(onBack = onDone)
    DetourTitle(pluralStringResource(R.plurals.links_count, links.size, links.size), onDone)
    LazyColumn(Modifier.weight(1f, fill = false).padding(horizontal = 24.dp)) {
        items(links) { link ->
            Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
                Text(link.title, style = MaterialTheme.typography.bodyMedium.asName())
                if (link.title != link.url) {
                    Text(link.url, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 16.dp), Arrangement.End) {
        Button(onDone) { Text(stringResource(R.string.done)) }
    }
}

@Composable
fun DetourTitle(title: String, onBack: () -> Unit) {
    Row(Modifier.padding(start = 8.dp, end = 24.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        SymbolButton(R.drawable.ic_arrow_back, R.string.back, onBack)
        Text(title, Modifier.padding(start = 8.dp).semantics { heading() }, style = MaterialTheme.typography.titleLarge)
    }
}

/** After "Get new link", what arrives next is most likely that one. */
@Composable
private fun AwaitedCard(app: App, form: AddForm, busy: Boolean, onContinue: (ULong) -> Unit) {
    val awaited by app.downloads.awaited.collectAsState()
    val items by app.downloads.items.collectAsState()
    val download = items.find { it.id == awaited }?.info?.takeIf { it.needsNewLink } ?: return
    if (!form.isSingleFile) return
    Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.secondaryContainer) {
        Column(Modifier.fillMaxWidth().padding(start = 16.dp, top = 12.dp, end = 8.dp, bottom = 4.dp)) {
            Text(stringResource(R.string.is_new_link, download.filename), Modifier.padding(end = 8.dp), style = MaterialTheme.typography.bodyMedium)
            TextButton({ onContinue(download.id) }, Modifier.align(Alignment.End), enabled = !busy) {
                Text(stringResource(R.string.continue_download))
            }
        }
    }
}

/** Asks what to do with what is in the list already. */
@Composable
fun KnownDialog(adder: Adder) {
    val question = adder.question ?: return
    ConfirmDialog(
        title = stringResource(R.string.known_title),
        text = when {
            question.total == 1 -> stringResource(R.string.known_text, question.first)
            question.count == 1 -> stringResource(R.string.known_one_of, question.first, question.total)
            else -> stringResource(R.string.known_some_of, question.count, question.total)
        },
        confirm = stringResource(R.string.download_again),
        dismiss = stringResource(R.string.skip),
        onConfirm = { question.answer(again = true) },
        onDismiss = { question.answer(again = false) },
    )
}

@Composable
private fun FormTitle(modifier: Modifier) = Text(
    stringResource(R.string.add_download),
    modifier.padding(bottom = 16.dp).semantics { heading() },
    style = MaterialTheme.typography.titleLarge,
)

@Composable
private fun FormButtons(
    busy: Boolean,
    /** Of many, which one is being added. */
    progress: Pair<Int, Int>?,
    enabled: Boolean,
    onAdd: () -> Unit,
    onCancel: () -> Unit,
    modifier: Modifier,
) = Row(
    modifier.fillMaxWidth(),
    Arrangement.spacedBy(8.dp, Alignment.End),
    Alignment.CenterVertically,
) {
    if (progress != null) {
        Text(stringResource(R.string.adding, progress.first, progress.second), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
    }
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
    LaunchedEffect(entry) { entry.inspect(app.downloads::engine) }
    DetourTitle(stringResource(R.string.choose_files), onDone)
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
private fun FolderRow(directory: String, hint: String?, enabled: Boolean, onDirectory: (String) -> Unit) {
    var choosing by rememberSaveable { mutableStateOf(false) }
    Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainerHighest) {
        TextRow(
            stringResource(R.string.folder),
            listOfNotNull(folderName(directory), hint).joinToString("\n"),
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
