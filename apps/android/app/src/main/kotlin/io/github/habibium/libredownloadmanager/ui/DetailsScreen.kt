package io.github.habibium.libredownloadmanager.ui

import android.os.Build
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.ChartData
import io.github.habibium.libredownloadmanager.DownloadItem
import io.github.habibium.libredownloadmanager.FileTree
import io.github.habibium.libredownloadmanager.Format
import io.github.habibium.libredownloadmanager.Help
import io.github.habibium.libredownloadmanager.Links
import io.github.habibium.libredownloadmanager.LocalNetwork
import io.github.habibium.libredownloadmanager.Moments
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.Waiting
import io.github.habibium.libredownloadmanager.any
import io.github.habibium.libredownloadmanager.asLong
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadDetails
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.Kind
import io.github.habibium.libredownloadmanager.engine.Peer
import io.github.habibium.libredownloadmanager.engine.Priority
import io.github.habibium.libredownloadmanager.engine.Source
import io.github.habibium.libredownloadmanager.engine.SourceRole
import io.github.habibium.libredownloadmanager.engine.SourceState
import io.github.habibium.libredownloadmanager.engine.TorrentDetails
import io.github.habibium.libredownloadmanager.isFinished
import kotlinx.coroutines.launch

/** Everything about one download. [beside] the list or as a page of its own. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DetailsScreen(app: App, item: DownloadItem, actions: Actions, beside: Boolean, onClose: () -> Unit) {
    val info = item.info
    val status by app.downloads.status.collectAsState()
    val network by app.waiting.collectAsState()
    // Its time comes first.
    val waiting = network.takeIf { info.startAt == null && status.waitsUntil == null }
    val moving = info.state.isRunning || info.state == DownloadState.SEEDING
    val details by rememberPolled(item.id, active = moving) { app.downloads.details(item.id) }
    val list = rememberLazyListState()
    val scrolling = TopAppBarDefaults.pinnedScrollBehavior()
    // The name is at the top of the page already.
    val titleVisible by remember { derivedStateOf { list.firstVisibleItemIndex > 0 } }
    val torrent = remember(item.id) { TorrentState() }

    Scaffold(
        modifier = Modifier.nestedScroll(scrolling.nestedScrollConnection),
        topBar = {
            TopAppBar(
                title = { if (titleVisible) Text(info.filename, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                navigationIcon = {
                    if (beside) {
                        SymbolButton(R.drawable.ic_close, R.string.close_details, onClose)
                    } else {
                        SymbolButton(R.drawable.ic_arrow_back, R.string.back, onClose)
                    }
                },
                actions = {
                    var open by remember { mutableStateOf(false) }
                    Box {
                        SymbolButton(R.drawable.ic_more_vert, R.string.more_options, onClick = { open = true })
                        DropdownMenu(open, onDismissRequest = { open = false }) {
                            DownloadMenu(info, actions, withMain = false, onDone = { open = false })
                        }
                    }
                },
                colors = pageBarColors(),
                scrollBehavior = scrolling,
            )
        },
        snackbarHost = { if (!beside) SnackbarHost(actions.snackbars) },
        containerColor = pageColor,
        contentWindowInsets = WindowInsets.safeDrawing,
    ) { padding ->
        val direction = LocalLayoutDirection.current
        LazyColumn(
            Modifier.fillMaxSize(),
            list,
            PaddingValues(
                start = padding.calculateStartPadding(direction) + 16.dp,
                top = padding.calculateTopPadding(),
                end = padding.calculateEndPadding(direction) + 16.dp,
                bottom = padding.calculateBottomPadding() + 24.dp,
            ),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            section("head") { Head(info, waiting, actions) }
            if (info.state == DownloadState.FAILED) section("help") { HelpCard(app, info, actions) }
            if (info.hasFile && info.error != null) section("note") { Note(Help.plain(info.error.orEmpty())) }
            val known = details ?: return@LazyColumn
            if (moving && known.speedHistory.isNotEmpty() || known.peakSpeed > 0uL) {
                section("speed") { SpeedCard(info, known, moving) }
            }
            if (info.uploaded > 0uL || known.uploadHistory.any { it > 0uL }) section("sent") { SentCard(info, known, moving) }
            if (known.map.isNotEmpty() && !info.hasFile && hasProgress(info)) {
                section("parts") { PartsCard(info, known) }
            }
            sources(info, known)
            known.torrent?.let {
                files(it, info, torrent, onChoose = { files -> app.downloads.launch { selectFiles(info.id, files) } })
                peers(it, torrent)
            }
            about(info, known, actions)
        }
    }
}

private val pageWidth = Modifier.widthIn(max = 720.dp).fillMaxWidth()

private fun LazyListScope.section(key: String, content: @Composable () -> Unit) = item(key) {
    Box(pageWidth.padding(bottom = 16.dp)) { content() }
}

private fun LazyListScope.heading(key: String, @StringRes title: Int, figures: @Composable () -> String?) = item(key) {
    Heading(stringResource(title), pageWidth.padding(start = 4.dp, top = 8.dp, bottom = 8.dp), figures())
}

/** What is what and how far it is. */
@Composable
private fun Head(info: Download, waiting: Waiting?, actions: Actions) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 4.dp), Arrangement.spacedBy(16.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            RoundIcon(iconFor(info), 56.dp)
            Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
                SelectionContainer {
                    Text(
                        info.filename,
                        Modifier.semantics { heading() },
                        style = MaterialTheme.typography.titleLarge.asName(),
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        if (info.state.waits && waiting != null) stringResource(waiting.text) else shortStatus(info),
                        style = MaterialTheme.typography.bodyMedium,
                        color = if (info.state == DownloadState.FAILED) {
                            MaterialTheme.colorScheme.error
                        } else {
                            MaterialTheme.colorScheme.onSurfaceVariant
                        },
                    )
                    Marks(info)
                }
            }
        }
        val fraction = info.fraction?.toFloat()
        if (fraction != null && !info.hasFile && hasProgress(info)) {
            val total = info.total?.asLong() ?: 0
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(verticalAlignment = Alignment.Bottom) {
                    Text(
                        stringResource(R.string.percent, Format.percent(info.downloaded.asLong(), total)),
                        Modifier.weight(1f),
                        style = MaterialTheme.typography.displaySmall,
                    )
                    if (info.etaText.isNotEmpty()) Text(info.etaText.keepUnits(), Modifier.spoken(info.etaText), style = MaterialTheme.typography.titleMedium)
                }
                LinearProgressIndicator({ fraction }, Modifier.fillMaxWidth().height(8.dp), progressColor(info.state))
                Text(
                    info.sizeText.keepUnits(),
                    Modifier.spoken(info.sizeText),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        } else if (info.sizeText.isNotEmpty()) {
            Text(info.sizeText.keepUnits(), Modifier.spoken(info.sizeText), style = MaterialTheme.typography.titleMedium)
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            val main = MainAction.of(info)
            // After a failure, the card below offers what helps.
            if (info.state != DownloadState.FAILED) {
                Button({ main.run(actions, info) }) { ButtonContent(main.icon, main.label) }
            }
            if (info.canStartLater && info.startAt != null) {
                FilledTonalButton({ actions.startNow(listOf(info)) }) { ButtonContent(R.drawable.ic_play_arrow, R.string.start_now) }
                FilledTonalButton({ actions.question = Question.Start(info) }) { ButtonContent(R.drawable.ic_schedule, R.string.change_time) }
            }
            if (info.isPage && info.hasFile && actions.fetchesVideos) {
                FilledTonalButton({ actions.videoPage = info.url }) { ButtonContent(R.drawable.ic_movie, R.string.look_for_video) }
            }
            if (info.unpacked != null) {
                FilledTonalButton({ actions.openUnpacked(info) }) { ButtonContent(R.drawable.ic_unarchive, R.string.open_unpacked) }
            } else if (info.canBeUnpacked) {
                FilledTonalButton({ actions.unpack(info) }) { ButtonContent(R.drawable.ic_unarchive, R.string.unpack) }
            }
            if (info.hasFile && info.kind != Kind.TORRENT) {
                FilledTonalButton({ actions.share(info) }) { ButtonContent(R.drawable.ic_share, R.string.share) }
            }
            if (info.hasFile) {
                FilledTonalButton({ actions.showInFiles(info) }) { ButtonContent(R.drawable.ic_folder, R.string.show_in_files) }
            }
            if (info.state == DownloadState.SEEDING) {
                FilledTonalButton({ actions.pause(listOf(info)) }) { ButtonContent(R.drawable.ic_pause, R.string.stop_seeding) }
            }
            if (!info.state.isFinished && !info.hasFile) {
                FilledTonalButton({ actions.question = Question.Limit(info) }) {
                    ButtonContent(R.drawable.ic_speed, R.string.limit_speed)
                }
            }
        }
        if (!info.state.isFinished && !info.hasFile) {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(stringResource(R.string.priority), style = MaterialTheme.typography.titleSmall)
                Choices(priorityChoices(), info.priority, { actions.prioritize(listOf(info), it) })
            }
        }
    }
}

/** Before anything has arrived, an empty bar and map only make sense if that is about to change. */
private fun hasProgress(info: Download) = !info.state.isFinished || info.downloaded > 0uL

/** Without the reason of a failure, which has a card of its own. */
@Composable
private fun shortStatus(info: Download) =
    if (info.state == DownloadState.FAILED) stringResource(R.string.failed) else info.statusText

@Composable
private fun ButtonContent(icon: Int, @StringRes label: Int) {
    Symbol(icon, Modifier.size(20.dp))
    Text(stringResource(label), Modifier.padding(start = 8.dp))
}

@Composable
private fun HelpCard(app: App, info: Download, actions: Actions) {
    val context = LocalContext.current
    val awaited by app.downloads.awaited.collectAsState()
    val blocked by produceState(false, info.url) {
        value = Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN &&
            LocalNetwork.blocked(context, listOf(info.url)).isNotEmpty()
    }
    val help = remember(info.error, info.needsNewLink, blocked, awaited) { Help.of(info, blocked, isAwaited = awaited == info.id) }
    Surface(
        Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.extraLarge,
        color = MaterialTheme.colorScheme.errorContainer,
        contentColor = MaterialTheme.colorScheme.onErrorContainer,
    ) {
        Column(Modifier.padding(20.dp), Arrangement.spacedBy(8.dp)) {
            Text(Help.plain(info.error.orEmpty()).replaceFirstChar(Char::titlecase), style = MaterialTheme.typography.titleMedium)
            Text(stringResource(help.text), style = MaterialTheme.typography.bodyMedium)
            FlowRow(Modifier.padding(top = 4.dp), Arrangement.spacedBy(8.dp)) {
                help.steps.forEachIndexed { index, step ->
                    if (index == 0) {
                        Button({ actions.take(step, info) }) { Text(stringResource(step.label)) }
                    } else {
                        TextButton({ actions.take(step, info) }) {
                            Text(stringResource(step.label), color = MaterialTheme.colorScheme.onErrorContainer)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SpeedCard(info: Download, details: DownloadDetails, moving: Boolean) {
    val average = Format.speed(minOf(details.averageSpeed, details.peakSpeed))
    val highest = Format.speed(details.peakSpeed)
    SpeedPanel(
        title = stringResource(R.string.speed_title),
        now = info.speed.asLong().takeIf { moving },
        samples = remember(details) { details.speedHistory.toSamples() },
        figures = listOf(stringResource(R.string.average) to average, stringResource(R.string.highest) to highest),
        color = MaterialTheme.colorScheme.primary,
        description = stringResource(R.string.speed_description, Format.speed(info.speed), average, highest),
        limit = info.speedLimit.asLong(),
    )
}

@Composable
private fun SentCard(info: Download, details: DownloadDetails, moving: Boolean) {
    val total = info.total?.asLong() ?: 0
    SpeedPanel(
        title = stringResource(R.string.sent_title),
        now = info.uploadSpeed.asLong().takeIf { moving },
        samples = remember(details) { details.uploadHistory.toSamples() },
        figures = listOfNotNull(
            stringResource(R.string.in_total) to Format.size(info.uploaded),
            if (total > 0) {
                stringResource(R.string.share_ratio) to stringResource(R.string.percent, (info.uploaded.asLong() * 100.0 / total).toInt())
            } else {
                null
            },
        ),
        color = uploadColor,
        description = stringResource(R.string.sent_description, Format.speed(info.uploadSpeed), Format.size(info.uploaded)),
        height = 96.dp,
    )
}

@Composable
private fun PartsCard(info: Download, details: DownloadDetails) = Card {
    val total = info.total?.asLong() ?: 0
    val connections = remember(details) {
        details.connections.mapNotNull { ChartData.cellOf(it, total, details.map.size) }.distinct()
    }
    val percent = stringResource(R.string.percent, Format.percent(info.downloaded.asLong(), total))
    val count = details.connections.size
    val connected = if (count > 0) pluralStringResource(R.plurals.connections_count, count, count) else null
    var touched by remember { mutableStateOf<Int?>(null) }
    val stretch = touched?.takeIf { it < details.map.size }?.let { cell ->
        val (start, end) = ChartData.stretchOf(cell, total, details.map.size)
        stringResource(R.string.stretch, Format.size(start), Format.size(end), details.map[cell].toInt())
    }
    Heading(stringResource(R.string.parts_title), figures = stretch ?: connected)
    PartsMap(
        details.map,
        connections,
        MaterialTheme.colorScheme.primary,
        cardColor,
        description = stringResource(R.string.parts_description, listOfNotNull(percent, connected).joinToString(", ")),
        touched = touched,
        onTouch = { touched = it },
    )
    PartsLegend(MaterialTheme.colorScheme.primary, connected = count > 0)
}

private fun LazyListScope.sources(info: Download, details: DownloadDetails) {
    // A single server tells nothing new, unless one can see how it is used.
    val single = details.sources.size < 2
    if (single && (info.kind == Kind.TORRENT || info.connections == 0u || details.sources.isEmpty())) return
    heading("sources", R.string.sources_title) { null }
    val received = details.sources.sumOf { it.downloaded.asLong() }
    itemsIndexed(details.sources, key = { index, _ -> "source $index" }) { index, source ->
        SourceRow(source, received, index, details.sources.size)
    }
    gap("after sources")
}

private fun LazyListScope.gap(key: String) = item(key) { Box(Modifier.height(16.dp)) }

/** One of several rows that belong together. */
@Composable
private fun Item(index: Int, count: Int, trailing: @Composable (() -> Unit)? = null, content: @Composable () -> Unit) {
    SegmentedListItem(
        shapes = ListItemDefaults.segmentedShapes(index, count),
        modifier = pageWidth.padding(bottom = ListItemDefaults.SegmentedGap),
        trailingContent = trailing,
        colors = ListItemDefaults.segmentedColors(containerColor = cardColor),
        content = content,
    )
}

@Composable
private fun SourceRow(source: Source, received: Long, index: Int, count: Int) = Item(index, count) {
    val used = source.state == SourceState.ACTIVE
    val share = Format.percent(source.downloaded.asLong(), received)
    Column(Modifier.semantics(mergeDescendants = true) {}, Arrangement.spacedBy(6.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Symbol(
                when (source.state) {
                    SourceState.ACTIVE -> R.drawable.ic_arrow_downward
                    SourceState.IDLE -> R.drawable.ic_pause
                    SourceState.SLOW -> R.drawable.ic_speed
                    SourceState.FAILED -> R.drawable.ic_error
                },
                Modifier.size(18.dp),
            )
            Text(source.host, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
            if (source.downloaded > 0uL) Text(stringResource(R.string.percent, share), style = MaterialTheme.typography.titleSmall)
        }
        val connections = source.connections.toInt()
        val facts = listOfNotNull(
            when (source.role) {
                SourceRole.ORIGIN -> null
                SourceRole.MIRROR -> stringResource(R.string.mirror)
                SourceRole.PROXY -> stringResource(R.string.proxy)
            },
            when (source.state) {
                SourceState.ACTIVE -> pluralStringResource(R.plurals.connections_count, connections, connections)
                SourceState.IDLE -> stringResource(R.string.source_idle)
                SourceState.SLOW -> stringResource(R.string.source_slow)
                SourceState.FAILED -> stringResource(R.string.source_failed)
            },
            Format.speed(source.speed).takeIf { source.speed > 0uL },
        )
        Text(
            facts.joinToString(" · ").keepUnits(),
            Modifier.spoken(facts.joinToString()),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (source.downloaded > 0uL) {
            ShareBar(
                source.downloaded.asLong().toFloat() / received,
                if (used) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline,
            )
        }
        source.note?.let {
            Text(
                it.replaceFirstChar(Char::titlecase),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** What is open and visible of the files and peers. */
private class TorrentState {
    var openFolders by mutableStateOf<Set<String>?>(null)
    var peers by mutableIntStateOf(PEERS)

    /** What the user has just chosen, until the engine reports the same. */
    var choice by mutableStateOf<Set<UInt>?>(null)

    companion object {
        const val PEERS = 5
    }
}

private fun LazyListScope.files(torrent: TorrentDetails, info: Download, state: TorrentState, onChoose: (List<UInt>) -> Unit) {
    if (torrent.files.isEmpty()) {
        if (info.state.isFinished) return
        heading("files", R.string.files_title) { null }
        item("files waiting") {
            Box(pageWidth.padding(bottom = 16.dp)) {
                Card { Text(stringResource(R.string.files_waiting), style = MaterialTheme.typography.bodyMedium) }
            }
        }
        return
    }
    val tree = FileTree(torrent.files)
    val reported = torrent.files.filter { it.selected }.mapTo(HashSet()) { it.index }
    if (state.choice == reported) state.choice = null
    val chosen = state.choice ?: reported
    val open = state.openFolders ?: if (tree.files.size <= 20) tree.folders.mapTo(HashSet()) { it.path } else emptySet()
    val rows = tree.rows(open)
    heading("files", R.string.files_title) {
        pluralStringResource(R.plurals.files_chosen, torrent.files.size, chosen.size, torrent.files.size, Format.size(tree.size(chosen)))
    }
    itemsIndexed(rows, key = { _, node -> "file ${node.path}" }) { index, node ->
        Surface(
            pageWidth.padding(bottom = ListItemDefaults.SegmentedGap),
            shape = ListItemDefaults.segmentedShapes(index, rows.size).shape,
            color = cardColor,
        ) {
            FileRow(
                node,
                node.choice(chosen),
                open = node.path in open,
                showProgress = true,
                onChoose = { choose ->
                    val new = if (choose) chosen + node.indexes else chosen - node.indexes.toSet()
                    // Without any file, there would be nothing to download.
                    if (new.isNotEmpty()) {
                        state.choice = new
                        onChoose(new.sorted())
                    }
                },
                onOpen = { state.openFolders = if (node.path in open) open - node.path else open + node.path },
            )
        }
    }
    gap("after files")
}

private fun LazyListScope.peers(torrent: TorrentDetails, state: TorrentState) {
    if (torrent.peers.isEmpty() && torrent.knownPeers == 0u) return
    heading("peers", R.string.peers_title) {
        stringResource(R.string.peers_figures, torrent.peers.size, torrent.knownPeers.toInt())
    }
    val shown = torrent.peers.take(state.peers)
    val more = torrent.peers.size - shown.size
    itemsIndexed(shown, key = { index, _ -> "peer $index" }) { index, peer ->
        PeerRow(peer, index, shown.size + if (more > 0) 1 else 0)
    }
    if (more > 0) {
        item("more peers") {
            Item(shown.size, shown.size + 1) {
                TextButton({ state.peers = Int.MAX_VALUE }) { Text(stringResource(R.string.show_all_peers, torrent.peers.size)) }
            }
        }
    }
    gap("after peers")
}

@Composable
private fun PeerRow(peer: Peer, index: Int, count: Int) = Item(index, count) {
    Column(Modifier.semantics(mergeDescendants = true) {}, Arrangement.spacedBy(4.dp)) {
        Text(peer.client.ifEmpty { stringResource(R.string.unknown_client) }, style = MaterialTheme.typography.bodyLarge)
        val speeds = listOfNotNull(
            stringResource(R.string.down, Format.speed(peer.speed)).takeIf { peer.speed > 0uL },
            stringResource(R.string.up, Format.speed(peer.uploadSpeed)).takeIf { peer.uploadSpeed > 0uL },
        )
        Text(
            (listOf(peer.address) + speeds).joinToString(" · ").keepUnits(),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        val percent = (peer.progress.coerceIn(0.0, 1.0) * 100).toInt()
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            ShareBar(peer.progress.toFloat(), MaterialTheme.colorScheme.outline, Modifier.weight(1f), height = 4.dp)
            Text(stringResource(R.string.percent, percent), style = MaterialTheme.typography.bodySmall)
        }
    }
}

private class Fact(@param:StringRes val name: Int, val value: String, val copies: Boolean = false) {
    val shown get() = if (copies) Links.withoutPassword(value) else value.keepUnits()
}

private fun LazyListScope.about(info: Download, details: DownloadDetails, actions: Actions) {
    heading("about", R.string.about_title) { null }
    item("facts") {
        val facts = facts(info, details)
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            facts.forEachIndexed { index, fact ->
                Item(
                    index,
                    facts.size,
                    trailing = if (fact.copies) {
                        { SymbolButton(R.drawable.ic_content_copy, R.string.copy, onClick = { actions.copy(fact.name, fact.value) }) }
                    } else {
                        null
                    },
                ) {
                    Column(Modifier.semantics(mergeDescendants = true) {}) {
                        Text(
                            stringResource(fact.name),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Text(fact.shown, style = MaterialTheme.typography.bodyLarge)
                    }
                }
            }
        }
    }
}

@Composable
private fun facts(info: Download, details: DownloadDetails): List<Fact> = buildList {
    val context = LocalContext.current
    details.media?.let { media ->
        if (media.title.isNotEmpty()) add(Fact(R.string.video_title, media.title))
        val origin = listOf(media.author, media.site).filter(String::isNotEmpty).joinToString(" · ")
        if (origin.isNotEmpty()) add(Fact(R.string.video_origin, origin))
        media.duration?.let { add(Fact(R.string.video_length, Format.playingTime(it.toLong()))) }
        if (media.quality.isNotEmpty()) add(Fact(R.string.quality, media.quality))
    }
    if (info.url.isNotEmpty()) add(Fact(R.string.link, info.url, copies = true))
    info.page?.let { add(Fact(R.string.found_on, it, copies = true)) }
    add(Fact(R.string.folder, folderName(info.directory)))
    info.unpacked?.let { add(Fact(R.string.unpacked_to, folderName(it))) }
    info.startAt?.let { add(Fact(R.string.starts_at, Moments.of(context, it.toLong()))) }
    if (info.speedLimit > 0uL && !info.hasFile) add(Fact(R.string.speed_limit, Format.speed(info.speedLimit)))
    if (info.createdAt > 0uL) add(Fact(R.string.added_at, Moments.of(context, info.createdAt.toLong())))
    info.finishedAt?.takeIf { info.hasFile }?.let { add(Fact(R.string.finished_at, Moments.of(context, it.toLong()))) }
    if (details.activeSeconds > 0uL) add(Fact(if (info.hasFile) R.string.took else R.string.active_time, Format.duration(details.activeSeconds.toLong())))
    if (!info.hasFile && info.kind == Kind.HTTP) {
        val answer = when (info.resumable) {
            true -> R.string.resumable_yes
            false -> R.string.resumable_no
            null -> R.string.resumable_unknown
        }
        add(Fact(R.string.resumable, stringResource(answer)))
    }
    details.checksum?.let { add(Fact(R.string.checksum, it, copies = true)) }
    if (info.verified) {
        add(Fact(R.string.verified, stringResource(if (info.kind == Kind.TORRENT) R.string.verified_torrent else R.string.verified_yes)))
    } else if (details.checksum != null && !info.state.isFinished) {
        add(Fact(R.string.verified, stringResource(R.string.verified_later)))
    }
    details.torrent?.let { torrent ->
        if (torrent.pieces > 0u) {
            add(Fact(R.string.pieces, stringResource(R.string.pieces_value, torrent.pieces.toInt(), Format.size(torrent.pieceLength.toLong()))))
        }
        if (torrent.infoHash.isNotEmpty()) add(Fact(R.string.info_hash, torrent.infoHash, copies = true))
        if (torrent.isPrivate) add(Fact(R.string.private_torrent, stringResource(R.string.private_value)))
        if (torrent.trackers.isNotEmpty()) add(Fact(R.string.trackers, torrent.trackers.joinToString("\n")))
    }
}

@Composable
fun priorityChoices() = listOf(
    Priority.LOW to stringResource(R.string.low),
    Priority.NORMAL to stringResource(R.string.normal),
    Priority.HIGH to stringResource(R.string.high),
)
