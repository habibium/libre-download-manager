package io.github.habibium.libredownloadmanager.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyGridItemScope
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
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.DownloadItem
import io.github.habibium.libredownloadmanager.Filter
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.SharedFiles
import io.github.habibium.libredownloadmanager.any
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.hasPartialData
import io.github.habibium.libredownloadmanager.isFinished
import io.github.habibium.libredownloadmanager.matching
import kotlinx.coroutines.launch

/** Something to answer before it happens. */
private sealed interface Question {
    data class Cancel(val download: Download) : Question
    data class Remove(val download: Download) : Question
    data class Limit(val download: Download) : Question
    data object Clear : Question
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MainScreen(app: App, onSettings: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val downloads = app.downloads
    val items by downloads.items.collectAsState()
    val settings by downloads.settings.collectAsState()
    val problem by downloads.problem.collectAsState()
    val waiting by app.waiting.collectAsState()

    var filter by rememberSaveable { mutableStateOf(Filter.All) }
    var searching by rememberSaveable { mutableStateOf(false) }
    val query = rememberTextFieldState()
    var adding by rememberSaveable { mutableStateOf(false) }
    var question by remember { mutableStateOf<Question?>(null) }
    val snackbars = remember { SnackbarHostState() }
    val grid = rememberLazyGridState()
    val shown = remember(items, filter, query.text) { items.matching(filter, query.text.trim().toString()) }
    val empty = items.isEmpty()
    val wide = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.width.toDp() } >= 600.dp

    ShowMessages(app, snackbars)
    if (empty) {
        filter = Filter.All
        searching = false
    }
    fun tell(message: String?) {
        if (message != null) scope.launch { snackbars.showSnackbar(message) }
    }
    fun closeSearch() {
        searching = false
        query.clearText()
    }
    BackHandler(searching, ::closeSearch)

    val onAction = remember {
        { action: RowAction, info: Download ->
            when (action) {
                RowAction.Open -> tell(SharedFiles.open(context, info.path))
                RowAction.Share -> tell(SharedFiles.share(context, info.path))
                RowAction.ShowInFiles -> tell(SharedFiles.showFolder(context, info.directory))
                RowAction.Pause -> downloads.launch { pause(info.id) }
                RowAction.Resume -> downloads.launch {
                    app.notifications.hideEnded(info.id)
                    resume(info.id)
                }
                RowAction.LimitSpeed -> question = Question.Limit(info)
                RowAction.CopyLink -> copyLink(context, info.url)
                RowAction.Cancel ->
                    if (info.downloaded > 0uL) question = Question.Cancel(info) else downloads.launch { cancel(info.id) }
                RowAction.Remove -> question = Question.Remove(info)
            }
        }
    }

    val scrolling = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(scrolling.nestedScrollConnection),
        topBar = {
            if (searching) {
                SearchBar(query, scrolling, ::closeSearch)
            } else {
                TopAppBar(
                    title = {
                        if (wide && !empty) {
                            Filters(filter, { filter = it })
                        } else {
                            Text(stringResource(if (empty) R.string.app_name else R.string.app_name_short))
                        }
                    },
                    actions = {
                        if (!empty) {
                            SymbolButton(R.drawable.ic_search, R.string.search, onClick = { searching = true })
                        }
                        MainMenu(
                            items,
                            onPauseAll = { downloads.launch { pauseAll() } },
                            onResumeAll = { downloads.launch { resumeAll() } },
                            onClear = {
                                if (items.any { it.hasPartialData }) {
                                    question = Question.Clear
                                } else {
                                    downloads.launch { clearFinished() }
                                }
                            },
                            onSettings = onSettings,
                        )
                    },
                    scrollBehavior = scrolling,
                )
            }
        },
        snackbarHost = { SnackbarHost(snackbars) },
        floatingActionButton = {
            if (!empty) {
                val atTop by remember { derivedStateOf { grid.firstVisibleItemIndex == 0 } }
                ExtendedFloatingActionButton(
                    text = { Text(stringResource(R.string.add_download)) },
                    icon = { Symbol(R.drawable.ic_add, stringResource(R.string.add_download).takeIf { !atTop }) },
                    onClick = { adding = true },
                    expanded = atTop,
                )
            }
        },
        contentWindowInsets = WindowInsets.safeDrawing,
    ) { padding ->
        val failure = problem
        when {
            failure != null -> Message(padding, R.drawable.ic_error, stringResource(R.string.engine_failed), failure) {
                Button({ downloads.open() }) { Text(stringResource(R.string.try_again)) }
            }
            // The engine is opening, which takes only a moment.
            settings == null -> {}
            empty -> Message(
                padding,
                R.drawable.ic_download,
                stringResource(R.string.empty_title),
                stringResource(R.string.empty_text),
            ) {
                Button({ adding = true }) { Text(stringResource(R.string.add_download)) }
            }
            else -> Column(Modifier.fillMaxSize()) {
                val chips = !wide && !searching
                if (chips) Filters(filter, { filter = it }, Modifier.padding(top = padding.calculateTopPadding()))
                val direction = LocalLayoutDirection.current
                val inner = PaddingValues(
                    start = padding.calculateStartPadding(direction) + 16.dp,
                    top = if (chips) 8.dp else padding.calculateTopPadding() + 8.dp,
                    end = padding.calculateEndPadding(direction) + 16.dp,
                    bottom = padding.calculateBottomPadding() + 16.dp,
                )
                if (shown.isEmpty()) {
                    NoMatch(inner, filter, searching = query.text.isNotBlank())
                } else {
                    DownloadGrid(shown, grid, inner) { item ->
                        DownloadRow(item, waiting, onAction, Modifier.animateItem())
                    }
                }
            }
        }
    }

    if (adding) {
        AddSheet(
            app,
            links = emptyList(),
            onAdded = { _, _ ->
                adding = false
                closeSearch()
                if (filter == Filter.Finished) filter = Filter.All
                // The newest download comes first.
                scope.launch { grid.scrollToItem(0) }
            },
            onDismiss = { adding = false },
        )
    }
    question?.let { Ask(app, it) { question = null } }
}

@Composable
private fun DownloadGrid(
    items: List<DownloadItem>,
    state: LazyGridState,
    padding: PaddingValues,
    row: @Composable LazyGridItemScope.(DownloadItem) -> Unit,
) {
    // Large text needs wider columns.
    val column = 340.dp * LocalDensity.current.fontScale.coerceAtLeast(1f)
    LazyVerticalGrid(
        columns = GridCells.Adaptive(column),
        modifier = Modifier.fillMaxSize(),
        state = state,
        // The button must not cover the last row.
        contentPadding = PaddingValues(
            start = padding.calculateStartPadding(LocalLayoutDirection.current),
            top = padding.calculateTopPadding(),
            end = padding.calculateEndPadding(LocalLayoutDirection.current),
            bottom = padding.calculateBottomPadding() + 72.dp,
        ),
        verticalArrangement = Arrangement.spacedBy(8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        items(items, key = { it.id.toLong() }) { row(it) }
    }
}

@Composable
private fun Filters(selected: Filter, onSelect: (Filter) -> Unit, modifier: Modifier = Modifier) {
    Row(
        modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp),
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
                label = { Text(stringResource(label)) },
                leadingIcon = if (filter == selected) {
                    { Symbol(R.drawable.ic_check, modifier = Modifier.padding(2.dp)) }
                } else {
                    null
                },
            )
        }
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
        scrollBehavior = scrolling,
    )
}

@Composable
private fun MainMenu(
    items: List<DownloadItem>,
    onPauseAll: () -> Unit,
    onResumeAll: () -> Unit,
    onClear: () -> Unit,
    onSettings: () -> Unit,
) {
    var open by remember { mutableStateOf(false) }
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
            if (items.isNotEmpty()) {
                entry(R.string.pause_all, items.any { it.canPause }, onPauseAll)
                entry(R.string.resume_all, items.any { it.state == DownloadState.PAUSED }, onResumeAll)
                entry(R.string.clear_finished, items.any { it.state.isFinished }, onClear)
                HorizontalDivider()
            }
            entry(R.string.settings, true, onSettings)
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
    filter == Filter.Active -> Message(padding, R.drawable.ic_download, stringResource(R.string.no_active))
    else -> Message(padding, R.drawable.ic_download, stringResource(R.string.no_finished))
}

/** Takes the place of the list. */
@Composable
private fun Message(
    padding: PaddingValues,
    icon: Int,
    title: String,
    text: String? = null,
    button: @Composable () -> Unit = {},
) {
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(padding).padding(32.dp),
        Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        RoundIcon(icon, 88.dp)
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

@Composable
private fun Ask(app: App, question: Question, onDone: () -> Unit) {
    val downloads = app.downloads
    when (question) {
        is Question.Cancel -> ConfirmDialog(
            title = stringResource(R.string.cancel_title),
            text = stringResource(R.string.cancel_text, question.download.filename),
            confirm = stringResource(R.string.cancel_confirm),
            onConfirm = {
                onDone()
                downloads.launch { cancel(question.download.id) }
            },
            onDismiss = onDone,
        )
        is Question.Remove -> {
            val download = question.download
            val losesData = !download.state.isFinished || download.hasPartialData
            RemoveDialog(
                text = stringResource(
                    if (losesData) R.string.remove_partial_text else R.string.remove_text,
                    download.filename,
                ),
                offerFile = download.state == DownloadState.COMPLETED,
                onConfirm = { deleteFile ->
                    onDone()
                    app.notifications.hideEnded(download.id)
                    downloads.launch { remove(download.id, deleteFile) }
                },
                onDismiss = onDone,
            )
        }
        is Question.Limit -> SpeedLimitDialog(
            name = question.download.filename,
            limit = question.download.speedLimit,
            onConfirm = { limit ->
                onDone()
                downloads.launch { setSpeedLimit(question.download.id, limit) }
            },
            onDismiss = onDone,
        )
        Question.Clear -> ConfirmDialog(
            title = stringResource(R.string.clear_title),
            text = stringResource(R.string.clear_text_partial),
            confirm = stringResource(R.string.clear_confirm),
            onConfirm = {
                onDone()
                downloads.launch { clearFinished() }
            },
            onDismiss = onDone,
        )
    }
}

/** Only the screen in front shows what went wrong. */
@Composable
fun ShowMessages(app: App, snackbars: SnackbarHostState) {
    val owner = LocalLifecycleOwner.current
    LaunchedEffect(owner) {
        owner.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            app.downloads.messages.collect { snackbars.showSnackbar(it) }
        }
    }
}

private fun copyLink(context: Context, link: String) {
    val clip = ClipData.newPlainText(context.getString(R.string.link), link)
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
    // Later versions confirm this themselves.
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
        Toast.makeText(context, R.string.link_copied, Toast.LENGTH_SHORT).show()
    }
}
