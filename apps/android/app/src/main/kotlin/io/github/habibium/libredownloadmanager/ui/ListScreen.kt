package io.github.habibium.libredownloadmanager.ui

import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FloatingToolbarDefaults
import androidx.compose.material3.HorizontalFloatingToolbar
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.TopAppBarScrollBehavior
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.derivedStateOf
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.ClipboardOffer
import io.github.habibium.libredownloadmanager.DownloadItem
import io.github.habibium.libredownloadmanager.Filter
import io.github.habibium.libredownloadmanager.Format
import io.github.habibium.libredownloadmanager.Look
import io.github.habibium.libredownloadmanager.Moments
import io.github.habibium.libredownloadmanager.Offer
import io.github.habibium.libredownloadmanager.PlanBanner
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.Space
import io.github.habibium.libredownloadmanager.any
import io.github.habibium.libredownloadmanager.asLong
import io.github.habibium.libredownloadmanager.engine.Category
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.SettingsChange
import io.github.habibium.libredownloadmanager.infos
import io.github.habibium.libredownloadmanager.isFinished
import io.github.habibium.libredownloadmanager.matching
import io.github.habibium.libredownloadmanager.usedBy
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The downloads. [shown] is the one whose details are next to the list, [covered] whether something hides it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ListScreen(
    app: App,
    actions: Actions,
    shown: ULong?,
    covered: Boolean,
    onShow: (ULong) -> Unit,
    onStatistics: () -> Unit,
    onPageLinks: () -> Unit,
    onSelecting: (Boolean) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val downloads = app.downloads
    val items by downloads.items.collectAsState()
    val settings by downloads.settings.collectAsState()
    val problem by downloads.problem.collectAsState()
    val waiting by app.waiting.collectAsState()
    val status by downloads.status.collectAsState()

    var category by rememberSaveable { mutableStateOf<String?>(null) }
    var filter by rememberSaveable { mutableStateOf(Filter.All) }
    var searching by rememberSaveable { mutableStateOf(false) }
    val query = rememberTextFieldState()
    var adding by rememberSaveable { mutableStateOf(false) }
    // From the clipboard, for the form.
    var offered by rememberSaveable { mutableStateOf(emptyList<String>()) }
    var offersPage by rememberSaveable { mutableStateOf(false) }
    val page = actions.videoPage
    if (page != null) {
        LaunchedEffect(page) {
            offered = listOf(page)
            offersPage = true
            adding = true
            actions.videoPage = null
        }
    }
    val clipboard = remember { ClipboardOffer(context, app.preferences) }
    val hasFocus = LocalWindowInfo.current.isWindowFocused
    LaunchedEffect(hasFocus) { if (hasFocus) clipboard.look() }
    // Null unless something is being selected.
    var selection by remember { mutableStateOf<Set<ULong>?>(null) }
    val selected = selection?.intersect(items.mapTo(HashSet()) { it.id })
    val grid = rememberLazyGridState()
    val categories = remember(items, settings?.categories) { settings?.categories.orEmpty().usedBy(items) }
    if (category != null && categories.none { it.id == category }) category = null
    val visible = remember(items, filter, query.text, category) { items.matching(filter, query.text.trim().toString(), category) }
    val empty = items.isEmpty()

    if (empty) {
        filter = Filter.All
        searching = false
    }
    LaunchedEffect(selected == null, selected?.isEmpty()) {
        // All that was selected is gone. The menu begins without any.
        if (selected?.isEmpty() == true && selection?.isNotEmpty() == true) selection = null
        onSelecting(selected != null)
    }
    fun closeSearch() {
        searching = false
        query.clearText()
    }
    BackHandler(searching && !covered, ::closeSearch)
    BackHandler(selected != null && !covered) { selection = null }

    val scrolling = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(scrolling.nestedScrollConnection),
        topBar = {
            when {
                selected != null -> SelectionBar(
                    count = selected.size,
                    scrolling = scrolling,
                    onAll = { selection = visible.mapTo(HashSet()) { it.id } },
                    onClose = { selection = null },
                )
                searching -> SearchBar(query, scrolling, ::closeSearch)
                else -> TopAppBar(
                    title = { Text(stringResource(if (empty) R.string.app_name else R.string.app_name_short)) },
                    actions = {
                        if (!empty) SymbolButton(R.drawable.ic_search, R.string.search, onClick = { searching = true })
                        MainMenu(items, actions, onSelect = { selection = emptySet() }, onPageLinks, app)
                    },
                    colors = pageBarColors(),
                    scrollBehavior = scrolling,
                )
            }
        },
        snackbarHost = { SnackbarHost(actions.snackbars) },
        floatingActionButton = {
            if (!empty && selected == null) {
                val atTop by remember { derivedStateOf { grid.firstVisibleItemIndex == 0 } }
                ExtendedFloatingActionButton(
                    text = { Text(stringResource(R.string.add_download)) },
                    // Screen readers get only this name, not the text.
                    icon = { Symbol(R.drawable.ic_add, description = stringResource(R.string.add_download)) },
                    onClick = { adding = true },
                    // It would cover much of a low window.
                    expanded = atTop && !isWindowLow,
                )
            }
        },
        containerColor = pageColor,
        contentWindowInsets = WindowInsets.safeDrawing,
    ) { padding ->
        val failure = problem
        when {
            failure != null -> Message(padding, R.drawable.ic_error, stringResource(R.string.engine_failed), failure) {
                Button({ downloads.open() }) { Text(stringResource(R.string.try_again)) }
            }
            // The engine is opening, which takes only a moment.
            settings == null -> {}
            empty -> Column(Modifier.padding(padding)) {
                Column(Modifier.padding(horizontal = 16.dp)) { ClipboardNotice(clipboard, actions) { offered = it; adding = true } }
                Welcome(PaddingValues(), onAdd = { adding = true })
            }
            else -> Box(Modifier.fillMaxSize()) {
                Column(Modifier.fillMaxSize().padding(top = padding.calculateTopPadding())) {
                    if (!searching) Filters(items, filter, { filter = it }, categories, category, { category = it })
                    val direction = LocalLayoutDirection.current
                    val inner = PaddingValues(
                        start = padding.calculateStartPadding(direction) + 16.dp,
                        top = 8.dp,
                        end = padding.calculateEndPadding(direction) + 16.dp,
                        // The button and the toolbar must not cover the last row.
                        bottom = padding.calculateBottomPadding() + 88.dp,
                    )
                    if (visible.isEmpty()) {
                        NoMatch(inner, filter, searching = query.text.isNotBlank())
                    } else {
                        DownloadGrid(grid, inner) {
                            if (!searching && selected == null) {
                                item(key = "overview", span = { GridItemSpan(maxLineSpan) }) {
                                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                        ClipboardNotice(clipboard, actions) { offered = it; adding = true }
                                        PlanNotices(app, items, actions)
                                        Overview(app, items, active = !covered, actions, onStatistics)
                                    }
                                }
                            }
                            items(visible, key = { it.id.toLong() }) { item ->
                                DownloadRow(
                                    item,
                                    waiting.takeIf { status.waitsUntil == null },
                                    actions,
                                    selected = selected?.contains(item.id),
                                    shown = selected == null && item.id == shown,
                                    onClick = {
                                        val current = selection
                                        if (current == null) onShow(item.id) else selection = current.toggle(item.id).ifEmpty { null }
                                    },
                                    onLongClick = { selection = (selection ?: emptySet()).toggle(item.id).ifEmpty { null } },
                                    modifier = Modifier.animateItem(),
                                )
                            }
                        }
                    }
                }
                AnimatedVisibility(
                    selected != null,
                    Modifier.align(Alignment.BottomCenter).padding(bottom = padding.calculateBottomPadding() + 16.dp),
                ) {
                    val chosen = items.infos().filter { it.id in selected.orEmpty() }
                    SelectionToolbar(chosen, actions, onDone = { selection = null })
                }
            }
        }
    }

    if (adding) {
        AddSheet(
            app,
            offer = Offer(offered, look = if (offersPage) Look.Everywhere else Look.Nowhere),
            onDone = { count, id ->
                adding = false
                offered = emptyList()
                offersPage = false
                closeSearch()
                category = null
                if (count == 0) {
                    // It is in the list already, and stays as it is.
                    if (id != null) onShow(id)
                    return@AddSheet
                }
                if (filter == Filter.Finished) filter = Filter.All
                // The newest download comes first.
                scope.launch { grid.scrollToItem(0) }
            },
            onDismiss = {
                adding = false
                offered = emptyList()
                offersPage = false
            },
        )
    }
}

private fun <T> Set<T>.toggle(item: T) = if (item in this) this - item else this + item

@Composable
private fun DownloadGrid(
    state: LazyGridState,
    padding: PaddingValues,
    content: LazyGridScope.() -> Unit,
) {
    // Large text needs wider columns.
    val column = 340.dp * LocalDensity.current.fontScale.coerceAtLeast(1f)
    LazyVerticalGrid(
        columns = GridCells.Adaptive(column),
        modifier = Modifier.fillMaxSize(),
        state = state,
        contentPadding = padding,
        verticalArrangement = Arrangement.spacedBy(8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        content = content,
    )
}

/** The speed of everything while something runs, and a warning before the space runs out. */
@Composable
private fun Overview(app: App, items: List<DownloadItem>, active: Boolean, actions: Actions, onStatistics: () -> Unit) {
    val states = remember(items) { items.infos().map { it.state } }
    val running = states.count { it.isRunning }
    val seeding = states.count { it == DownloadState.SEEDING }
    val moving = running + seeding > 0
    val space by rememberPolled(Unit, active && moving, interval = 5.seconds) {
        withContext(Dispatchers.IO) { Space(Space.free(), Space.neededBy(app.downloads.items.value.infos())) }
    }
    val stats by rememberPolled(Unit, active && moving) { app.downloads.stats() }
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
        space?.takeIf { it.lacking > 0 }?.let { SpaceWarning(it, actions) }
        val current = stats
        if (moving && current != null) {
            Surface(shape = MaterialTheme.shapes.large, color = cardColor) {
                Column(
                    Modifier.fillMaxWidth()
                        .clickable(onClickLabel = stringResource(R.string.show_statistics), onClick = onStatistics)
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                    Arrangement.spacedBy(8.dp),
                ) {
                    val history = remember(current) { current.speedHistory.toSamples() }
                    BoxWithConstraints {
                        // Enough for "999.9 MB/s" on one line.
                        val figures = 148.dp * LocalDensity.current.fontScale
                        val beside = maxWidth - figures >= 88.dp
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
                                Column(if (beside) Modifier.width(figures) else Modifier) {
                                    SpeedFigure(R.drawable.ic_arrow_downward, R.string.download_speed, current.speed)
                                    if (current.uploadSpeed > 0uL || seeding > 0) {
                                        SpeedFigure(R.drawable.ic_arrow_upward, R.string.upload_speed, current.uploadSpeed, small = true)
                                    }
                                }
                                if (beside) Sparkline(history, MaterialTheme.colorScheme.primary, Modifier.weight(1f).height(48.dp))
                            }
                            if (!beside) Sparkline(history, MaterialTheme.colorScheme.primary, Modifier.fillMaxWidth().height(48.dp))
                        }
                    }
                    val queued = states.count { it == DownloadState.QUEUED }
                    val texts = listOfNotNull(
                        pluralStringResource(R.plurals.running, running, running).takeIf { running > 0 },
                        pluralStringResource(R.plurals.queued, queued, queued).takeIf { queued > 0 },
                        pluralStringResource(R.plurals.seeding, seeding, seeding).takeIf { seeding > 0 },
                    )
                    Text(
                        texts.joinToString(" · ").keepUnits(),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

val DownloadState.isRunning
    get() = this == DownloadState.CONNECTING || this == DownloadState.DOWNLOADING ||
        this == DownloadState.RETRYING || this == DownloadState.CHECKING || this == DownloadState.PROCESSING

fun List<ULong>.toSamples() = LongArray(size) { this[it].asLong() }

@Composable
fun SpeedFigure(icon: Int, @StringRes name: Int, speed: ULong, small: Boolean = false) {
    val description = stringResource(name)
    val text = Format.speed(speed)
    Row(
        Modifier.clearAndSetSemantics { contentDescription = "$description $text" },
        Arrangement.spacedBy(6.dp),
        Alignment.CenterVertically,
    ) {
        Symbol(icon, Modifier.height(if (small) 16.dp else 20.dp))
        Text(
            text.keepUnits(),
            style = if (small) MaterialTheme.typography.titleSmall else MaterialTheme.typography.titleLarge,
        )
    }
}

@Composable
fun SpaceWarning(space: Space, actions: Actions) {
    Surface(
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.errorContainer,
        contentColor = MaterialTheme.colorScheme.onErrorContainer,
    ) {
        BoxWithConstraints(Modifier.fillMaxWidth().padding(start = 16.dp, top = 4.dp, end = 8.dp, bottom = 4.dp)) {
            val beside = maxWidth >= 520.dp * LocalDensity.current.fontScale
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Symbol(R.drawable.ic_warning, if (beside) Modifier.align(Alignment.CenterVertically) else Modifier.padding(top = 8.dp))
                Column(Modifier.weight(1f).align(Alignment.CenterVertically)) {
                    Text(
                        stringResource(R.string.space_lacking, Format.size(space.needed), Format.size(space.lacking)).keepUnits(),
                        Modifier.padding(top = 8.dp, end = 8.dp, bottom = if (beside) 8.dp else 0.dp),
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    if (!beside) FreeSpaceButton(actions, Modifier.align(Alignment.End))
                }
                if (beside) FreeSpaceButton(actions, Modifier.align(Alignment.CenterVertically))
            }
        }
    }
}

@Composable
private fun FreeSpaceButton(actions: Actions, modifier: Modifier) = TextButton(
    actions::freeSpace,
    modifier,
    colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.onErrorContainer),
) { Text(stringResource(R.string.free_space_action)) }

/** A line that tells something and offers what helps. */
@Composable
fun Notice(icon: Int, text: String, button: String?, onClick: () -> Unit, onDismiss: (() -> Unit)? = null) = Surface(
    shape = MaterialTheme.shapes.large,
    color = MaterialTheme.colorScheme.secondaryContainer,
) {
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp, top = 4.dp, end = 4.dp, bottom = 4.dp).heightIn(min = 48.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Symbol(icon)
        FlowRow(
            Modifier.weight(1f),
            Arrangement.spacedBy(8.dp, Alignment.Start),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            Text(text.keepUnits(), Modifier.weight(1f).widthIn(min = 160.dp).padding(vertical = 4.dp).spoken(text), style = MaterialTheme.typography.bodyMedium)
            if (button != null) {
                TextButton(onClick, colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.onSecondaryContainer)) {
                    Text(button)
                }
            }
        }
        if (onDismiss != null) SymbolButton(R.drawable.ic_close, R.string.close, onDismiss)
    }
}

@Composable
private fun ClipboardNotice(offer: ClipboardOffer, actions: Actions, onTake: (List<String>) -> Unit) {
    if (!offer.isThere) return
    val nothing = stringResource(R.string.nothing_to_paste)
    Notice(R.drawable.ic_content_paste, stringResource(R.string.link_in_clipboard), stringResource(R.string.add), onClick = {
        val links = offer.take()
        if (links.isEmpty()) actions.tell(nothing) else onTake(links)
    }, onDismiss = offer::dismiss)
}

/** Why nothing runs, or why it is slow. */
@Composable
private fun PlanNotices(app: App, items: List<DownloadItem>, actions: Actions) {
    val status by app.downloads.status.collectAsState()
    val settings by app.downloads.settings.collectAsState()
    val waiting = remember(items) { items.infos().filter { it.state == DownloadState.QUEUED && it.startAt == null } }
    val runs = remember(items) { items.infos().any { it.state.isRunning } }
    for (banner in PlanBanner.of(status, settings ?: return, waiting.isNotEmpty(), runs)) {
        when (banner) {
            is PlanBanner.Waiting -> Notice(
                R.drawable.ic_schedule,
                stringResource(R.string.waits_until, Moments.soon(LocalContext.current, banner.until.toLong())),
                stringResource(R.string.start_now),
                onClick = { actions.startNow(waiting) },
            )
            is PlanBanner.Slow -> Notice(
                R.drawable.ic_speed,
                stringResource(R.string.is_slow, Format.speed(banner.limit)),
                stringResource(R.string.turn_off).takeIf { banner.canTurnOff },
                onClick = { app.downloads.launch { updateSettings(SettingsChange(slowNow = false)) } },
            )
        }
    }
}

@Composable
private fun Filters(
    items: List<DownloadItem>,
    selected: Filter,
    onSelect: (Filter) -> Unit,
    /** Only those that have downloads. */
    categories: List<Category>,
    category: String?,
    onCategory: (String?) -> Unit,
) {
    val states = remember(items) { items.infos().map { it.state } }
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp),
        Arrangement.spacedBy(8.dp),
    ) {
        for ((filter, label) in listOf(
            Filter.All to R.string.filter_all,
            Filter.Active to R.string.filter_active,
            Filter.Finished to R.string.filter_finished,
        )) {
            FilterChip(
                selected = filter == selected,
                onClick = { onSelect(filter) },
                label = { Text(stringResource(R.string.filter_count, stringResource(label), states.count(filter::accepts))) },
                leadingIcon = if (filter == selected) {
                    { Symbol(R.drawable.ic_check, Modifier.padding(2.dp)) }
                } else {
                    null
                },
            )
        }
        // With a single one there is nothing to choose.
        if (categories.size < 2 && category == null) return@Row
        for (item in categories) {
            FilterChip(
                selected = item.id == category,
                onClick = { onCategory(item.id.takeIf { it != category }) },
                label = { Text(item.name) },
                leadingIcon = { Symbol(if (item.id == category) R.drawable.ic_check else iconForCategory(item.id), Modifier.size(18.dp)) },
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SelectionBar(count: Int, scrolling: TopAppBarScrollBehavior, onAll: () -> Unit, onClose: () -> Unit) = TopAppBar(
    title = {
        Text(if (count == 0) stringResource(R.string.select_downloads) else pluralStringResource(R.plurals.selected, count, count))
    },
    navigationIcon = { SymbolButton(R.drawable.ic_close, R.string.end_selection, onClose) },
    actions = { SymbolButton(R.drawable.ic_select_all, R.string.select_all, onAll) },
    colors = pageBarColors(),
    scrollBehavior = scrolling,
)

@Composable
private fun SelectionToolbar(chosen: List<Download>, actions: Actions, onDone: () -> Unit) {
    var priorityOpen by remember { mutableStateOf(false) }
    HorizontalFloatingToolbar(expanded = true, colors = FloatingToolbarDefaults.vibrantFloatingToolbarColors()) {
        SymbolButton(R.drawable.ic_pause, R.string.pause, enabled = chosen.any { it.canPause }, onClick = {
            actions.pause(chosen)
            onDone()
        })
        SymbolButton(R.drawable.ic_play_arrow, R.string.resume, enabled = chosen.any { it.canResume }, onClick = {
            actions.resume(chosen)
            onDone()
        })
        Box {
            val possible = chosen.any { !it.state.isFinished && !it.hasFile }
            SymbolButton(R.drawable.ic_low_priority, R.string.priority, enabled = possible, onClick = { priorityOpen = true })
            DropdownMenu(priorityOpen, onDismissRequest = { priorityOpen = false }) {
                for ((priority, label) in priorities) {
                    DropdownMenuItem(
                        text = { Text(stringResource(label)) },
                        onClick = {
                            priorityOpen = false
                            actions.prioritize(chosen, priority)
                            onDone()
                        },
                    )
                }
            }
        }
        SymbolButton(R.drawable.ic_delete, R.string.remove, enabled = chosen.isNotEmpty(), onClick = {
            actions.remove(chosen)
            onDone()
        })
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SearchBar(query: TextFieldState, scrolling: TopAppBarScrollBehavior, onClose: () -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (query.text.isEmpty()) focus.requestFocus() }
    TopAppBar(
        title = {
            TextField(
                state = query,
                modifier = Modifier.fillMaxWidth().focusRequester(focus),
                placeholder = { Text(stringResource(R.string.search_downloads)) },
                lineLimits = TextFieldLineLimits.SingleLine,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                textStyle = MaterialTheme.typography.bodyLarge,
                colors = TextFieldDefaults.colors(
                    focusedContainerColor = Color.Transparent,
                    unfocusedContainerColor = Color.Transparent,
                    focusedIndicatorColor = Color.Transparent,
                    unfocusedIndicatorColor = Color.Transparent,
                ),
            )
        },
        navigationIcon = { SymbolButton(R.drawable.ic_arrow_back, R.string.close_search, onClose) },
        actions = {
            if (query.text.isNotEmpty()) {
                SymbolButton(R.drawable.ic_close, R.string.clear_text, onClick = { query.clearText() })
            }
        },
        colors = pageBarColors(),
        scrollBehavior = scrolling,
    )
}

@Composable
private fun MainMenu(items: List<DownloadItem>, actions: Actions, onSelect: () -> Unit, onPageLinks: () -> Unit, app: App) {
    var open by remember { mutableStateOf(false) }
    val settings by app.downloads.settings.collectAsState()
    val slow = settings?.slowNow == true
    @Composable
    fun entry(@StringRes label: Int, enabled: Boolean, action: () -> Unit) = DropdownMenuItem(
        text = { Text(stringResource(label)) },
        enabled = enabled,
        onClick = {
            open = false
            action()
        },
    )
    Box {
        SymbolButton(R.drawable.ic_more_vert, R.string.more_options, onClick = { open = true })
        DropdownMenu(open, onDismissRequest = { open = false }) {
            entry(R.string.page_links_menu, settings != null, onPageLinks)
            DropdownMenuItem(
                text = { Text(stringResource(R.string.slow_mode)) },
                modifier = Modifier.semantics { toggleableState = ToggleableState(slow) },
                enabled = settings != null,
                trailingIcon = if (slow) ({ Symbol(R.drawable.ic_check, Modifier.size(20.dp)) }) else null,
                onClick = {
                    open = false
                    app.downloads.launch { updateSettings(SettingsChange(slowNow = !slow)) }
                },
            )
            entry(R.string.select_menu, items.isNotEmpty(), onSelect)
            entry(R.string.pause_all, items.any { it.canPause }) { app.downloads.launch { pauseAll() } }
            entry(R.string.resume_all, items.any { it.state == DownloadState.PAUSED }) { app.downloads.launch { resumeAll() } }
            entry(R.string.clear_finished, items.any { it.state.isFinished }, actions::clearFinished)
        }
    }
}

@Composable
private fun NoMatch(padding: PaddingValues, filter: Filter, searching: Boolean) = when {
    searching -> Message(
        padding,
        R.drawable.ic_search,
        stringResource(R.string.no_results),
        stringResource(R.string.no_results_text),
    )
    filter == Filter.Active ->
        Message(padding, R.drawable.ic_download, stringResource(R.string.no_active), stringResource(R.string.no_active_text))
    else ->
        Message(padding, R.drawable.ic_download, stringResource(R.string.no_finished), stringResource(R.string.no_finished_text))
}

/** Shows the ways to begin. */
@Composable
private fun Welcome(padding: PaddingValues, onAdd: () -> Unit) {
    Message(padding, R.drawable.ic_download, stringResource(R.string.empty_title), stringResource(R.string.empty_text)) {
        Button(onAdd) { Text(stringResource(R.string.add_download)) }
        Column(Modifier.widthIn(max = 420.dp).padding(top = 16.dp), Arrangement.spacedBy(12.dp)) {
            for ((icon, text) in listOf(
                R.drawable.ic_share to R.string.empty_share,
                R.drawable.ic_hub to R.string.empty_torrent,
                R.drawable.ic_language to R.string.empty_firefox,
            )) {
                Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
                    RoundIcon(icon, 40.dp, color = MaterialTheme.colorScheme.surfaceContainerHighest)
                    Text(
                        stringResource(text),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

/** Takes the place of a list. */
@Composable
fun Message(
    padding: PaddingValues,
    icon: Int,
    title: String,
    text: String? = null,
    iconSize: Dp = 88.dp,
    button: @Composable () -> Unit = {},
) {
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(padding).padding(32.dp),
        Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        RoundIcon(icon, iconSize)
        Text(
            title,
            Modifier.semantics { heading() },
            style = MaterialTheme.typography.headlineSmall,
            textAlign = TextAlign.Center,
        )
        if (text != null) {
            Text(
                text,
                Modifier.widthIn(max = 400.dp),
                style = MaterialTheme.typography.bodyLarge.copy(lineBreak = LineBreak.Heading),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
            )
        }
        button()
    }
}
