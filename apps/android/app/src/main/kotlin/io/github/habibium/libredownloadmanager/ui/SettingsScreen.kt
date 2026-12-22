package io.github.habibium.libredownloadmanager.ui

import android.content.Intent
import android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS
import android.provider.Settings.EXTRA_APP_PACKAGE
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Slider
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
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
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.BuildConfig
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.SpeedLimit
import io.github.habibium.libredownloadmanager.engine.Settings
import io.github.habibium.libredownloadmanager.engine.SettingsChange
import kotlin.math.roundToInt

const val MAX_CONNECTIONS = 32
private const val MAX_CONCURRENT = 20
private const val MAX_RETRIES = 100
private const val WEBSITE = "https://github.com/habibium/libre-download-manager"

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(app: App, notificationsOn: Boolean, onBack: () -> Unit) {
    val settings by app.downloads.settings.collectAsState()
    val unmeteredOnly by app.preferences.unmeteredOnly.collectAsState()
    val snackbars = remember { SnackbarHostState() }
    val scrolling = TopAppBarDefaults.pinnedScrollBehavior()
    ShowMessages(app, snackbars)
    Scaffold(
        modifier = Modifier.nestedScroll(scrolling.nestedScrollConnection),
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.settings)) },
                navigationIcon = { SymbolButton(R.drawable.ic_arrow_back, R.string.back, onBack) },
                scrollBehavior = scrolling,
            )
        },
        snackbarHost = { SnackbarHost(snackbars) },
        contentWindowInsets = WindowInsets.safeDrawing,
    ) { padding ->
        Column(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(padding).padding(horizontal = 16.dp),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterHorizontally,
        ) {
            settings?.let { DownloadSettings(app, it, notificationsOn) }
            Section(R.string.section_network) {
                SwitchRow(
                    stringResource(R.string.wifi_only),
                    stringResource(R.string.wifi_only_text),
                    unmeteredOnly,
                    app.preferences::setUnmeteredOnly,
                )
                settings?.let { TotalSpeedLimit(app, it) }
            }
            Section(R.string.section_about) { About() }
        }
    }
}

@Composable
private fun Section(title: Int, content: @Composable () -> Unit) {
    Column(Modifier.widthIn(max = 640.dp).fillMaxWidth()) {
        Text(
            stringResource(title),
            Modifier.padding(start = 16.dp, top = 16.dp, bottom = 8.dp).semantics { heading() },
            style = MaterialTheme.typography.titleSmall,
            color = MaterialTheme.colorScheme.primary,
        )
        Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainerLow) {
            Column(Modifier.padding(vertical = 4.dp)) { content() }
        }
    }
}

@Composable
private fun DownloadSettings(app: App, settings: Settings, notificationsOn: Boolean) {
    var choosing by rememberSaveable { mutableStateOf(false) }
    fun change(change: SettingsChange) = app.downloads.launch { updateSettings(change) }
    Section(R.string.section_downloads) {
        TextRow(
            stringResource(R.string.download_folder),
            folderName(settings.downloadDir),
            Modifier.clickable { choosing = true },
        ) { Symbol(R.drawable.ic_folder) }
        NumberRow(
            stringResource(R.string.simultaneous),
            stringResource(R.string.simultaneous_text),
            settings.maxConcurrent.toInt(),
            1..MAX_CONCURRENT,
        ) { change(SettingsChange(maxConcurrent = it.toUInt())) }
        NumberRow(
            stringResource(R.string.connections_per_download),
            stringResource(R.string.connections_text),
            settings.connections.toInt(),
            1..MAX_CONNECTIONS,
        ) { change(SettingsChange(connections = it.toUInt())) }
        NumberRow(
            stringResource(R.string.retries),
            stringResource(R.string.retries_text),
            settings.maxRetries.toInt(),
            0..MAX_RETRIES,
        ) { change(SettingsChange(maxRetries = it.toUInt())) }
        NotificationSettings(notificationsOn)
    }
    if (choosing) {
        FolderDialog(
            settings.downloadDir,
            onConfirm = {
                choosing = false
                change(SettingsChange(downloadDir = it))
            },
            onDismiss = { choosing = false },
        )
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
private fun TotalSpeedLimit(app: App, settings: Settings) {
    var editing by rememberSaveable { mutableStateOf(false) }
    val limit = settings.speedLimit
    val value = if (limit > 0uL) "${SpeedLimit.format(limit)} ${stringResource(R.string.megabytes_per_second)}" else null
    TextRow(
        stringResource(R.string.speed_limit),
        listOfNotNull(value ?: stringResource(R.string.unlimited), stringResource(R.string.limit_speed_text))
            .joinToString(" · "),
        Modifier.clickable { editing = true },
    )
    if (editing) {
        SpeedLimitDialog(
            name = null,
            limit = limit,
            onConfirm = {
                editing = false
                app.downloads.launch { updateSettings(SettingsChange(speedLimit = it)) }
            },
            onDismiss = { editing = false },
        )
    }
}

@Composable
private fun NotificationSettings(on: Boolean) {
    val context = LocalContext.current
    TextRow(
        stringResource(R.string.notifications),
        stringResource(if (on) R.string.notifications_on else R.string.notifications_off),
        Modifier.clickable {
            val intent = Intent(ACTION_APP_NOTIFICATION_SETTINGS).putExtra(EXTRA_APP_PACKAGE, context.packageName)
            context.startActivity(intent)
        },
    ) { Symbol(R.drawable.ic_open_in_new) }
}

@Composable
private fun About() {
    val context = LocalContext.current
    fun open(link: String) = runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, link.toUri())) }
    TextRow(stringResource(R.string.version), BuildConfig.VERSION_NAME)
    TextRow(stringResource(R.string.source_code), WEBSITE.removePrefix("https://"), Modifier.clickable { open(WEBSITE) }) {
        Symbol(R.drawable.ic_open_in_new)
    }
    TextRow(
        stringResource(R.string.license),
        "GPL-3.0-or-later",
        Modifier.clickable { open("https://www.gnu.org/licenses/gpl-3.0.html") },
    ) { Symbol(R.drawable.ic_open_in_new) }
}
