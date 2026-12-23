package io.github.habibium.libredownloadmanager.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.lazy.staggeredgrid.LazyVerticalStaggeredGrid
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridCells
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.Day
import io.github.habibium.libredownloadmanager.Format
import io.github.habibium.libredownloadmanager.Moments
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.Space
import io.github.habibium.libredownloadmanager.asLong
import io.github.habibium.libredownloadmanager.engine.Stats
import io.github.habibium.libredownloadmanager.infos
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private const val DAYS = 31

/** What the page shows, worked out away from the main thread. */
private class Figures(val stats: Stats, val days: List<Day>, val space: Space) {
    val speeds = stats.speedHistory.toSamples()
    val uploads = stats.uploadHistory.toSamples()
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun StatisticsScreen(app: App, actions: Actions) {
    val figures by rememberPolled(Unit, active = true) {
        app.downloads.stats()?.let { stats ->
            withContext(Dispatchers.IO) {
                // The drive of the chosen folder, or the shared storage if the engine does not know.
                val free = stats.freeSpace?.asLong() ?: Space.free()
                Figures(
                    stats,
                    Day.last(DAYS, stats.hours, Instant.now(), ZoneId.systemDefault()),
                    Space(free, Space.neededBy(app.downloads.items.value.infos())),
                )
            }
        }
    }
    val scrolling = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(scrolling.nestedScrollConnection),
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.statistics)) },
                colors = pageBarColors(),
                scrollBehavior = scrolling,
            )
        },
        snackbarHost = { SnackbarHost(actions.snackbars) },
        containerColor = pageColor,
        contentWindowInsets = WindowInsets.safeDrawing,
    ) { padding ->
        val known = figures ?: return@Scaffold
        if (known.stats.totalDownloaded == 0uL && known.speeds.none { it > 0 }) {
            Message(padding, R.drawable.ic_bar_chart, stringResource(R.string.no_statistics), stringResource(R.string.no_statistics_text))
            return@Scaffold
        }
        val direction = LocalLayoutDirection.current
        LazyVerticalStaggeredGrid(
            StaggeredGridCells.Adaptive(340.dp * LocalDensity.current.fontScale.coerceIn(1f, 1.6f)),
            Modifier.fillMaxSize(),
            contentPadding = PaddingValues(
                start = padding.calculateStartPadding(direction) + 16.dp,
                top = padding.calculateTopPadding() + 8.dp,
                end = padding.calculateEndPadding(direction) + 16.dp,
                bottom = padding.calculateBottomPadding() + 24.dp,
            ),
            verticalItemSpacing = 12.dp,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item("speed") { SpeedCard(known) }
            item("days") { DaysCard(known.days) }
            item("totals") { TotalsCard(known) }
            if (known.uploads.any { it > 0 }) item("sent") { SentCard(known) }
            item("space") { SpaceCard(known.space, actions) }
        }
    }
}

@Composable
private fun SpeedCard(figures: Figures) = Card {
    val samples = figures.speeds
    var age by remember { mutableStateOf<Int?>(null) }
    val scrubbed = age?.takeIf { it < samples.size }
    // Pauses are no part of the average.
    val average = Format.speed(samples.filter { it > 0 }.ifEmpty { listOf(0L) }.average().toLong())
    val highest = Format.speed(samples.maxOrNull() ?: 0)
    val now = Format.speed(figures.stats.speed)
    Heading(stringResource(R.string.speed_title))
    FlowRow(horizontalArrangement = Arrangement.spacedBy(24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Figure(
            if (scrubbed == null) stringResource(R.string.now) else stringResource(R.string.ago, Format.duration(scrubbed.toLong())),
            if (scrubbed == null) now else Format.speed(samples[samples.size - 1 - scrubbed]),
        )
        Figure(stringResource(R.string.average), average)
        Figure(stringResource(R.string.highest), highest)
    }
    if (samples.any { it > 0 }) {
        SpeedChart(
            samples = samples,
            color = MaterialTheme.colorScheme.primary,
            background = cardColor,
            description = stringResource(R.string.speed_description, now, average, highest),
            startLabel = agoLabel(),
            nowLabel = stringResource(R.string.now_axis),
            scrubbedAge = scrubbed,
            onScrub = { age = it },
        )
    } else {
        Note(stringResource(R.string.nothing_running))
    }
}

@Composable
private fun SentCard(figures: Figures) = Card {
    val now = Format.speed(figures.stats.uploadSpeed)
    Heading(stringResource(R.string.sent_title), figures = stringResource(R.string.now_figure, now))
    SpeedChart(
        samples = figures.uploads,
        color = uploadColor,
        background = cardColor,
        description = stringResource(R.string.sent_description, now, Format.size(figures.stats.totalUploaded)),
        startLabel = agoLabel(),
        nowLabel = stringResource(R.string.now_axis),
        height = 96.dp,
    )
}

@Composable
private fun DaysCard(days: List<Day>) = Card {
    // By date, so that midnight does not move the choice.
    var chosen by remember { mutableStateOf<LocalDate?>(null) }
    val index = days.indexOfFirst { it.date == chosen }.takeIf { it >= 0 }
    val most = days.maxBy { it.downloaded }
    val best = if (most.downloaded > 0) {
        stringResource(R.string.most_on, Format.size(most.downloaded), Moments.day(most.date))
    } else {
        null
    }
    val shown = days[index ?: days.lastIndex]
    val today = stringResource(R.string.today)
    val name = if (shown.date == days.last().date) today else Moments.day(shown.date)
    val text = listOf(name, Format.size(shown.downloaded), filesText(shown.files)).joinToString(" · ")
    Heading(stringResource(R.string.last_days, DAYS), figures = if (index == null) best else text)
    DayChart(
        days,
        index,
        onSelect = { chosen = it?.let { index -> days[index].date } },
        MaterialTheme.colorScheme.primary,
        cardColor,
        description = stringResource(R.string.days_description, DAYS, best ?: stringResource(R.string.nothing_downloaded)),
        selectedDescription = text,
        dayLabel = { if (it.date == days.last().date) today else Moments.shortDay(it.date) },
    )
}

@Composable
private fun filesText(files: Long) = pluralStringResource(R.plurals.files, files.coerceAtMost(Int.MAX_VALUE.toLong()).toInt(), files)

@Composable
private fun TotalsCard(figures: Figures) = Card {
    val days = figures.days
    val stats = figures.stats
    val total = Day(downloaded = stats.totalDownloaded.asLong(), uploaded = stats.totalUploaded.asLong(), files = stats.totalFiles.asLong())
    Heading(stringResource(R.string.downloaded_title))
    for ((name, sum) in listOf(
        stringResource(R.string.today) to days.last(),
        stringResource(R.string.days, 7) to Day.sum(days.takeLast(7)),
        stringResource(R.string.days, DAYS) to Day.sum(days),
        stringResource(R.string.in_total) to total,
    )) {
        Row(
            Modifier.fillMaxWidth().semantics(mergeDescendants = true) {},
            Arrangement.spacedBy(16.dp),
            Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(name, style = MaterialTheme.typography.bodyLarge)
                val more = listOfNotNull(
                    filesText(sum.files),
                    stringResource(R.string.sent_size, Format.size(sum.uploaded)).takeIf { sum.uploaded > 0 },
                )
                Note(more.joinToString(" · "))
            }
            Text(Format.size(sum.downloaded).keepUnits(), style = MaterialTheme.typography.titleLarge)
        }
    }
}

@Composable
private fun SpaceCard(space: Space, actions: Actions) {
    if (space.lacking > 0) return SpaceWarning(space, actions)
    Card {
        Heading(stringResource(R.string.free_space), figures = Format.size(space.free))
        if (space.needed > 0) {
            ShareBar(space.needed.toFloat() / space.free.coerceAtLeast(1), MaterialTheme.colorScheme.primary, height = 8.dp)
            Note(stringResource(R.string.space_needed, Format.size(space.needed)))
        } else {
            Note(stringResource(R.string.space_enough))
        }
    }
}

@Composable
private fun Note(text: String) = Text(
    text.keepUnits(),
    style = MaterialTheme.typography.bodyMedium,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
)
