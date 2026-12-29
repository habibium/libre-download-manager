package io.github.habibium.libredownloadmanager.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.selection.triStateToggleable
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.TriStateCheckbox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.Links
import io.github.habibium.libredownloadmanager.LocalNetwork
import io.github.habibium.libredownloadmanager.PageForm
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.engine.LinkKind
import io.github.habibium.libredownloadmanager.request
import io.github.habibium.libredownloadmanager.title
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/** The links on a web page, to choose from. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PageLinksScreen(app: App, onClose: () -> Unit) {
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    val downloads = app.downloads
    val settings by downloads.settings.collectAsState()
    val videos = settings?.media?.takeIf { downloads.fetchesVideos }?.request()
    val form = remember(settings?.categories, videos) {
        PageForm(downloads::engine, downloads::add, settings?.categories.orEmpty(), videos)
    }
    val address = rememberTextFieldState()
    val folder = rememberTextFieldState()
    val search = rememberTextFieldState()
    val focus = LocalFocusManager.current
    var looking by remember { mutableStateOf<Job?>(null) }
    var busy by remember { mutableStateOf(false) }
    var error by rememberSaveable { mutableStateOf<String?>(null) }
    val ready = form.progress == PageForm.Progress.Ready
    val requestPermission = rememberPermissionRequest()

    LaunchedEffect(form) { snapshotFlow { search.text.toString() }.collect { form.search = it } }
    fun look() {
        val link = PageForm.complete(address.text.toString())
        if (link.isEmpty()) return
        focus.clearFocus()
        error = null
        looking?.cancel()
        looking = scope.launch {
            address.setTextAndPlaceCursorAtEnd(link)
            if (LocalNetwork.blocked(app, listOf(link)).isNotEmpty()) requestPermission(LocalNetwork.PERMISSION)
            form.look(link)
            search.setTextAndPlaceCursorAtEnd("")
            folder.setTextAndPlaceCursorAtEnd(form.title.ifEmpty { LocalNetwork.hostOf(link).orEmpty() })
        }
    }
    fun submit() {
        busy = true
        error = null
        scope.launch {
            try {
                val outcome = form.submit(folder.text.toString())
                if (outcome.failures.isEmpty()) {
                    onClose()
                } else {
                    error = describeFailures(resources, outcome.total, outcome.failures.map { it.item.name to it.reason })
                }
            } finally {
                busy = false
            }
        }
    }
    KnownDialog(form.adder)

    val scrolling = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(scrolling.nestedScrollConnection),
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.page_links)) },
                navigationIcon = { SymbolButton(R.drawable.ic_arrow_back, R.string.back, onClose) },
                colors = pageBarColors(),
                scrollBehavior = scrolling,
            )
        },
        bottomBar = { if (ready) AddBar(form, busy, ::submit) },
        containerColor = pageColor,
        contentWindowInsets = WindowInsets.safeDrawing,
    ) { padding ->
        val direction = LocalLayoutDirection.current
        LazyColumn(
            Modifier.fillMaxSize(),
            contentPadding = PaddingValues(
                start = padding.calculateStartPadding(direction) + 16.dp,
                top = padding.calculateTopPadding(),
                end = padding.calculateEndPadding(direction) + 16.dp,
                bottom = padding.calculateBottomPadding() + 16.dp,
            ),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            item("address") { AddressField(address, isLooking = form.progress == PageForm.Progress.Looking, ::look) { looking?.cancel() } }
            when (val progress = form.progress) {
                PageForm.Progress.Idle, PageForm.Progress.Looking -> {}
                is PageForm.Progress.Failed -> item("failed") { Problem(progress.reason) }
                PageForm.Progress.Nothing -> item("nothing") { Problem(stringResource(R.string.no_links_on_page)) }
                PageForm.Progress.Ready -> chooser(form, folder, search, error)
            }
        }
    }
}

private val rowWidth = Modifier.widthIn(max = 720.dp).fillMaxWidth()

@Composable
private fun Problem(text: String) = Text(
    text,
    rowWidth.padding(vertical = 16.dp).semantics { liveRegion = LiveRegionMode.Polite },
    color = MaterialTheme.colorScheme.error,
)

@Composable
private fun AddressField(address: TextFieldState, isLooking: Boolean, onLook: () -> Unit, onStop: () -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (address.text.isEmpty()) focus.requestFocus() }
    Column(rowWidth.padding(top = 8.dp), Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(
            state = address,
            modifier = Modifier.fillMaxWidth().focusRequester(focus),
            label = { Text(stringResource(R.string.page_address)) },
            supportingText = { Text(stringResource(R.string.page_address_text)) },
            lineLimits = TextFieldLineLimits.SingleLine,
            keyboardOptions = linkKeyboard.copy(imeAction = ImeAction.Go),
            onKeyboardAction = { onLook() },
        )
        Row(Modifier.align(Alignment.End), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            if (isLooking) {
                CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
                TextButton(onStop) { Text(stringResource(R.string.dismiss)) }
            } else {
                Button(onLook, enabled = address.text.isNotBlank()) { Text(stringResource(R.string.show_page_links)) }
            }
        }
    }
}

private fun LazyListScope.chooser(
    form: PageForm,
    folder: TextFieldState,
    search: TextFieldState,
    error: String?,
) {
    item("filters") {
        Column(rowWidth.padding(top = 16.dp), Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(
                state = folder,
                modifier = Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.folder)) },
                supportingText = { Text(stringResource(R.string.page_folder_text)) },
                lineLimits = TextFieldLineLimits.SingleLine,
            )
            Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                for ((filter, count) in form.filters) {
                    FilterChip(
                        selected = filter == form.filter,
                        onClick = { form.filter = filter },
                        label = { Text(stringResource(R.string.filter_count, filterName(filter), count)) },
                    )
                }
            }
            OutlinedTextField(
                state = search,
                modifier = Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.search)) },
                leadingIcon = { Symbol(R.drawable.ic_search) },
                lineLimits = TextFieldLineLimits.SingleLine,
            )
            error?.let { Problem(it) }
        }
    }
    val visible = form.visible
    if (visible.isEmpty()) {
        item("no match") { Text(stringResource(R.string.no_results), rowWidth.padding(vertical = 24.dp)) }
        return
    }
    item("all") {
        val state = when {
            form.areAllVisibleChosen -> ToggleableState.On
            form.isAnyVisibleChosen -> ToggleableState.Indeterminate
            else -> ToggleableState.Off
        }
        Row(
            rowWidth.heightIn(min = 48.dp)
                .triStateToggleable(state, role = Role.Checkbox) { form.chooseVisible(state != ToggleableState.On) }
                .padding(horizontal = 16.dp),
            Arrangement.spacedBy(16.dp),
            Alignment.CenterVertically,
        ) {
            TriStateCheckbox(state, onClick = null)
            Text(stringResource(R.string.links_chosen, form.chosen.size, form.total), style = MaterialTheme.typography.titleSmall)
        }
    }
    items(visible, key = { it.id }) { row -> LinkRow(row, row.id in form.chosen) { form.toggle(row.id) } }
}

@Composable
private fun filterName(filter: PageForm.Filter) = when (filter) {
    PageForm.Filter.Files -> stringResource(R.string.all_files)
    is PageForm.Filter.Of -> filter.category.name
    PageForm.Filter.Torrents -> stringResource(R.string.section_torrents)
    PageForm.Filter.Videos -> stringResource(R.string.video_pages)
    PageForm.Filter.Pages -> stringResource(R.string.web_pages)
}

@Composable
private fun LinkRow(row: PageForm.Row, chosen: Boolean, onToggle: () -> Unit) {
    val link = row.link
    Row(
        rowWidth.heightIn(min = 56.dp).toggleable(chosen, role = Role.Checkbox, onValueChange = { onToggle() })
            .padding(horizontal = 16.dp, vertical = 8.dp),
        Arrangement.spacedBy(16.dp),
        Alignment.CenterVertically,
    ) {
        Checkbox(chosen, onCheckedChange = null)
        Column(Modifier.weight(1f)) {
            Text(link.title, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyLarge.asName())
            val more = link.label.takeIf { it.isNotEmpty() && it != link.title } ?: Links.withoutPassword(link.url).takeIf { it != link.title }
            if (more != null) {
                Text(
                    more,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        Symbol(
            when (link.kind) {
                LinkKind.TORRENT -> R.drawable.ic_hub
                LinkKind.MEDIA -> R.drawable.ic_movie
                LinkKind.PAGE -> R.drawable.ic_language
                LinkKind.FILE -> iconFor(link.filename.orEmpty())
            },
            Modifier.size(20.dp),
        )
    }
}

@Composable
private fun AddBar(form: PageForm, busy: Boolean, onAdd: () -> Unit) {
    val insets = WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom)
    Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh) {
        Row(
            Modifier.fillMaxWidth().windowInsetsPadding(insets).padding(horizontal = 16.dp, vertical = 8.dp),
            Arrangement.spacedBy(16.dp, Alignment.End),
            Alignment.CenterVertically,
        ) {
            val progress = form.adder.progress
            if (progress != null) Text(stringResource(R.string.adding, progress.first, progress.second), Modifier.weight(1f))
            val count = form.chosen.size
            Button(onAdd, enabled = count > 0 && !busy) {
                Text(if (count == 0) stringResource(R.string.add) else pluralStringResource(R.plurals.add_links, count, count))
            }
        }
    }
}
