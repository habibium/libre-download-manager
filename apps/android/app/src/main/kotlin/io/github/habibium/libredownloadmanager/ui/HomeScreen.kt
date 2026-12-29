package io.github.habibium.libredownloadmanager.ui

import androidx.activity.compose.BackHandler
import androidx.activity.compose.PredictiveBackHandler
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ShortNavigationBar
import androidx.compose.material3.ShortNavigationBarItem
import androidx.compose.material3.Text
import androidx.compose.material3.WideNavigationRail
import androidx.compose.material3.WideNavigationRailItem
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.Downloads
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.engine.Settings
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

private enum class Page(@param:DrawableRes val icon: Int, @param:StringRes val label: Int) {
    Downloads(R.drawable.ic_download, R.string.app_name_short),
    Statistics(R.drawable.ic_bar_chart, R.string.statistics),
    Settings(R.drawable.ic_settings, R.string.settings),
}

/** All pages of the app. [requested] is a download to show, for example after a tap on its notification. */
@Composable
fun HomeScreen(app: App, requested: ULong?, onRequestDone: () -> Unit, notificationsOn: Boolean) {
    val actions = rememberActions(app)
    var page by rememberSaveable { mutableStateOf(Page.Downloads) }
    var shownId by rememberSaveable { mutableStateOf<Long?>(null) }
    var selecting by remember { mutableStateOf(false) }
    var group by rememberSaveable { mutableStateOf<SettingsGroup?>(null) }
    var readsPage by rememberSaveable { mutableStateOf(false) }
    actions.showSettings = {
        page = Page.Settings
        group = it
    }
    val items by app.downloads.items.collectAsState()
    val shown = items.find { it.id.toLong() == shownId }
    val width = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.width.toDp() }
    val wide = width >= 600.dp
    val twoPanes = width >= 840.dp
    val pages = rememberSaveableStateHolder()

    if (requested != null) {
        LaunchedEffect(requested) {
            page = Page.Downloads
            shownId = requested.toLong()
            onRequestDone()
        }
    }
    ShowMessages(app, actions)
    Questions(app, actions)

    val coveredByDetails = page == Page.Downloads && shown != null && !twoPanes
    val covered = coveredByDetails || readsPage
    Box(Modifier.fillMaxSize().background(pageColor)) {
        Row(Modifier.fillMaxSize()) {
            if (wide) Box(if (covered) Modifier.clearAndSetSemantics {} else Modifier) { Rail(page) { page = it } }
            val inset = if (wide) {
                WindowInsets.safeDrawing.only(WindowInsetsSides.Start)
            } else {
                WindowInsets.navigationBars.only(WindowInsetsSides.Bottom)
            }
            // Screen readers must not wander below the page that covers it.
            Column(Modifier.weight(1f).fillMaxHeight().then(if (covered) Modifier.clearAndSetSemantics {} else Modifier)) {
                Box(Modifier.weight(1f).then(if (wide || !selecting) Modifier.consumeWindowInsets(inset) else Modifier)) {
                    pages.SaveableStateProvider(page) {
                        when (page) {
                            Page.Downloads -> Row {
                                Box(Modifier.weight(1f)) {
                                    ListScreen(
                                        app,
                                        actions,
                                        shown = shown?.id.takeIf { twoPanes },
                                        covered = covered,
                                        onShow = { shownId = it.toLong() },
                                        onStatistics = { page = Page.Statistics },
                                        onPageLinks = { readsPage = true },
                                        onSelecting = { selecting = it },
                                    )
                                }
                                if (twoPanes && shown != null) {
                                    Box(Modifier.width(paneWidth(width))) {
                                        DetailsScreen(app, shown, actions, beside = true, onClose = { shownId = null })
                                    }
                                }
                            }
                            Page.Statistics -> StatisticsScreen(app, actions)
                            Page.Settings -> SettingsScreen(app, actions, notificationsOn, group) { group = it }
                        }
                    }
                }
                // The toolbar of a selection takes its place.
                if (!wide && !selecting) Bar(page) { page = it }
            }
        }
        CoveringPage(shown.takeIf { coveredByDetails }, key = shown?.id, onClose = { shownId = null }) { item ->
            DetailsScreen(app, item, actions, beside = false, onClose = { shownId = null })
        }
        CoveringPage(Unit.takeIf { readsPage }, key = Unit, onClose = { readsPage = false }) {
            PageLinksScreen(app, onClose = { readsPage = false })
        }
    }
    BackHandler(page == Page.Downloads && twoPanes && shown != null && !readsPage) { shownId = null }
    // Leads back to the downloads before the app closes, but first out of a group of settings.
    val inGroup = page == Page.Settings && group != null && !twoPanes
    BackHandler(page != Page.Downloads && !inGroup && !readsPage) { page = Page.Downloads }
}

private fun paneWidth(window: Dp): Dp = (window * 0.48f).coerceAtMost(560.dp)

@Composable
private fun Bar(page: Page, onSelect: (Page) -> Unit) = ShortNavigationBar {
    for (item in Page.entries) {
        ShortNavigationBarItem(
            selected = item == page,
            onClick = { onSelect(item) },
            icon = { Symbol(item.icon) },
            label = { Text(stringResource(item.label)) },
        )
    }
}

@Composable
private fun Rail(page: Page, onSelect: (Page) -> Unit) = WideNavigationRail {
    for (item in Page.entries) {
        WideNavigationRailItem(
            selected = item == page,
            onClick = { onSelect(item) },
            icon = { Symbol(item.icon) },
            label = { Text(stringResource(item.label)) },
            railExpanded = false,
        )
    }
}

/** Lies over everything else while there is an [item], and follows the finger while it goes back. */
@Composable
private fun <T : Any> CoveringPage(item: T?, key: Any?, onClose: () -> Unit, content: @Composable (T) -> Unit) {
    val back = remember { Animatable(0f) }
    val scope = rememberCoroutineScope()
    // Stays until the page has moved away.
    var last by remember { mutableStateOf(item) }
    if (item != null) last = item
    PredictiveBackHandler(item != null) { events ->
        try {
            events.collect { back.snapTo(it.progress) }
            onClose()
        } catch (cancelled: CancellationException) {
            scope.launch { back.animateTo(0f) }
            throw cancelled
        }
    }
    if (item != null) LaunchedEffect(key) { back.snapTo(0f) }
    AnimatedVisibility(
        item != null,
        enter = slideInHorizontally { it / 4 } + fadeIn(),
        exit = slideOutHorizontally { it / 4 } + fadeOut(),
    ) {
        Box(
            Modifier
                .fillMaxSize()
                .graphicsLayer {
                    val scale = 1f - 0.1f * back.value
                    scaleX = scale
                    scaleY = scale
                    translationX = size.width * 0.04f * back.value
                    shape = RoundedCornerShape((back.value * 32).dp)
                    clip = true
                },
        ) { last?.let { content(it) } }
    }
}

/** Only the screen in front shows what went wrong. */
@Composable
fun ShowMessages(app: App, actions: Actions) {
    val owner = LocalLifecycleOwner.current
    LaunchedEffect(owner) {
        owner.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            app.downloads.messages.collect { actions.snackbars.showSnackbar(it) }
        }
    }
}
