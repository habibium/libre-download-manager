package io.github.habibium.libredownloadmanager.ui

import android.net.Network
import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Slider
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.Downloads
import io.github.habibium.libredownloadmanager.Format
import io.github.habibium.libredownloadmanager.Licenses
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.engine.SettingsChange
import kotlin.math.roundToInt
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

const val MAX_CONNECTIONS = 32

enum class SettingsGroup(@param:DrawableRes val icon: Int, @param:StringRes val title: Int, @param:StringRes val text: Int) {
    General(R.drawable.ic_folder, R.string.group_general, R.string.group_general_text),
    Downloads(R.drawable.ic_download, R.string.group_downloads, R.string.group_downloads_text),
    Speed(R.drawable.ic_speed, R.string.group_speed, R.string.group_speed_text),
    Videos(R.drawable.ic_movie, R.string.group_videos, R.string.group_videos_text),
    Network(R.drawable.ic_lan, R.string.group_network, R.string.group_network_text),
    Torrents(R.drawable.ic_hub, R.string.group_torrents, R.string.group_torrents_text),
    About(R.drawable.ic_description, R.string.group_about, R.string.group_about_text),
}

/** The groups, and the one that is [open] in their place or, on a wide screen, beside them. */
@Composable
fun SettingsScreen(app: App, actions: Actions, notificationsOn: Boolean, open: SettingsGroup?, onOpen: (SettingsGroup?) -> Unit) {
    val width = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.width.toDp() }
    val pages = rememberSaveableStateHolder()
    val page = @Composable { group: SettingsGroup, onBack: (() -> Unit)? ->
        pages.SaveableStateProvider(group) { GroupPage(app, actions, group, notificationsOn, onBack) }
    }
    if (width >= 840.dp) {
        val shown = open ?: SettingsGroup.General
        Row(Modifier.fillMaxSize()) {
            Box(Modifier.width(320.dp)) { Groups(actions, shown, onOpen, beside = true) }
            Box(Modifier.weight(1f)) { page(shown, null) }
        }
    } else if (open == null) {
        pages.SaveableStateProvider("groups") { Groups(actions, null, onOpen, beside = false) }
    } else {
        // Before those of the page, which come first then.
        BackHandler { onOpen(null) }
        page(open) { onOpen(null) }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SettingsPage(
    title: Int,
    actions: Actions,
    insets: WindowInsets,
    onBack: (() -> Unit)?,
    showMessages: Boolean = true,
    content: @Composable () -> Unit,
) {
    val scrolling = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(scrolling.nestedScrollConnection),
        topBar = {
            TopAppBar(
                title = { Text(stringResource(title)) },
                navigationIcon = { if (onBack != null) SymbolButton(R.drawable.ic_arrow_back, R.string.back, onBack) },
                windowInsets = insets.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top),
                colors = pageBarColors(),
                scrollBehavior = scrolling,
            )
        },
        snackbarHost = { if (showMessages) SnackbarHost(actions.snackbars) },
        containerColor = pageColor,
        contentWindowInsets = insets,
    ) { padding ->
        Column(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(padding).padding(horizontal = 16.dp),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterHorizontally,
        ) {
            content()
            Spacer(Modifier.height(16.dp))
        }
    }
}

@Composable
private fun Groups(actions: Actions, shown: SettingsGroup?, onOpen: (SettingsGroup) -> Unit, beside: Boolean) = SettingsPage(
    R.string.settings,
    actions,
    if (beside) WindowInsets.safeDrawing.only(WindowInsetsSides.Vertical + WindowInsetsSides.Start) else WindowInsets.safeDrawing,
    onBack = null,
    showMessages = !beside,
) {
    Surface(Modifier.widthIn(max = 640.dp).fillMaxWidth(), shape = MaterialTheme.shapes.extraLarge, color = cardColor) {
        Column {
            for (group in SettingsGroup.entries) {
                if (group == SettingsGroup.Videos && !actions.fetchesVideos) continue
                Surface(color = if (group == shown) MaterialTheme.colorScheme.secondaryContainer else cardColor) {
                    Row(
                        Modifier.fillMaxWidth().clickable { onOpen(group) }.semantics { if (beside) selected = group == shown }
                            .padding(start = 16.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RoundIcon(group.icon, 40.dp)
                        TextRow(stringResource(group.title), stringResource(group.text))
                    }
                }
            }
        }
    }
}

@Composable
private fun GroupPage(app: App, actions: Actions, group: SettingsGroup, notificationsOn: Boolean, onBack: (() -> Unit)?) {
    val current by app.downloads.settings.collectAsState()
    fun change(change: SettingsChange) = app.downloads.launch { updateSettings(change) }
    val insets = if (onBack == null) {
        WindowInsets.safeDrawing.only(WindowInsetsSides.Vertical + WindowInsetsSides.End)
    } else {
        WindowInsets.safeDrawing
    }
    var reading by rememberSaveable { mutableStateOf<Licenses?>(null) }
    reading?.let {
        BackHandler { reading = null }
        return LicenseScreen(it, insets) { reading = null }
    }
    SettingsPage(group.title, actions, insets, onBack) {
        if (group == SettingsGroup.About) {
            Section { About() }
            Section(R.string.licenses) { LicenseList(app) { reading = it } }
            return@SettingsPage
        }
        val settings = current ?: return@SettingsPage
        when (group) {
            SettingsGroup.General -> GeneralSettings(app, settings, notificationsOn, ::change)
            SettingsGroup.Downloads -> DownloadSettings(settings, ::change)
            SettingsGroup.Speed -> SpeedSettings(settings, ::change)
            SettingsGroup.Videos -> VideoSettings(app, settings.media) { change(SettingsChange(media = it)) }
            SettingsGroup.Network -> NetworkSettings(app, settings, ::change)
            SettingsGroup.Torrents -> TorrentSettings(settings, ::change)
            SettingsGroup.About -> {}
        }
    }
}

@Composable
fun Section(@StringRes title: Int? = null, content: @Composable () -> Unit) {
    Column(Modifier.widthIn(max = 640.dp).fillMaxWidth()) {
        if (title != null) Heading(stringResource(title), Modifier.padding(start = 4.dp, top = 16.dp, bottom = 8.dp))
        Surface(shape = MaterialTheme.shapes.extraLarge, color = cardColor) {
            Column(Modifier.padding(vertical = 8.dp)) { content() }
        }
    }
}

/** [onChange] is called once the finger is lifted. */
@Composable
fun NumberRow(title: String, text: String?, value: Int, range: IntRange, onChange: (Int) -> Unit) {
    var shown by remember(value) { mutableFloatStateOf(value.toFloat()) }
    val number = shown.roundToInt()
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).padding(end = 16.dp)) {
                Text(title, style = MaterialTheme.typography.bodyLarge)
                if (text != null) {
                    Text(
                        text,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            Text(number.toString(), style = MaterialTheme.typography.titleMedium)
        }
        Slider(
            value = shown,
            onValueChange = { shown = it },
            modifier = Modifier.semantics {
                contentDescription = title
                stateDescription = number.toString()
            },
            onValueChangeFinished = { if (number != value) onChange(number) },
            valueRange = range.first.toFloat()..range.last.toFloat(),
        )
    }
}

@Composable
fun LimitRow(title: Int, text: Int, limit: ULong, canBeOff: Boolean = true, onChange: (ULong) -> Unit) {
    var editing by rememberSaveable { mutableStateOf(false) }
    val value = if (limit > 0uL) Format.speed(limit) else stringResource(R.string.unlimited)
    TextRow(
        stringResource(title),
        "$value · ${stringResource(text)}".keepUnits(),
        Modifier.clickable { editing = true },
    )
    if (editing) {
        SpeedLimitDialog(
            title = stringResource(title),
            name = null,
            limit = limit,
            canBeOff = canBeOff,
            onConfirm = {
                editing = false
                onChange(it)
            },
            onDismiss = { editing = false },
        )
    }
}
