package io.github.habibium.libredownloadmanager.ui

import android.content.Intent
import android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS
import android.provider.Settings.EXTRA_APP_PACKAGE
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.FilterChip
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.BuildConfig
import io.github.habibium.libredownloadmanager.CategoryFields
import io.github.habibium.libredownloadmanager.Language
import io.github.habibium.libredownloadmanager.Licenses
import io.github.habibium.libredownloadmanager.Moments
import io.github.habibium.libredownloadmanager.ProxyFields
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.contains
import io.github.habibium.libredownloadmanager.engine.Category
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.Login
import io.github.habibium.libredownloadmanager.engine.ProxyMode
import io.github.habibium.libredownloadmanager.engine.ProxySettings
import io.github.habibium.libredownloadmanager.engine.Settings
import io.github.habibium.libredownloadmanager.engine.SettingsChange
import io.github.habibium.libredownloadmanager.engine.TimeWindow
import io.github.habibium.libredownloadmanager.hint
import io.github.habibium.libredownloadmanager.toggle
import java.time.DayOfWeek
import java.time.LocalTime
import java.time.format.TextStyle
import java.time.temporal.WeekFields
import kotlinx.coroutines.launch

private const val MAX_CONCURRENT = 20
private const val MAX_RETRIES = 100
private const val MAX_CATEGORIES = 50
private const val WEBSITE = "https://github.com/habibium/libre-download-manager"

@Composable
fun GeneralSettings(app: App, settings: Settings, notificationsOn: Boolean, change: (SettingsChange) -> Unit) {
    val offersClipboard by app.preferences.offersClipboard.collectAsState()
    var choosing by rememberSaveable { mutableStateOf(false) }
    Section {
        TextRow(
            stringResource(R.string.download_folder),
            folderName(settings.downloadDir),
            Modifier.clickable { choosing = true },
        ) { Symbol(R.drawable.ic_folder) }
        SwitchRow(
            stringResource(R.string.offer_clipboard),
            stringResource(R.string.offer_clipboard_text),
            offersClipboard,
            app.preferences::setOffersClipboard,
        )
        NotificationSettings(notificationsOn)
    }
    CategorySettings(settings, change)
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

@Composable
private fun CategorySettings(settings: Settings, change: (SettingsChange) -> Unit) = Section(R.string.categories) {
    var edited by remember { mutableStateOf<CategoryFields?>(null) }
    val categories = settings.categories
    SwitchRow(
        stringResource(R.string.sort_into_folders),
        stringResource(R.string.sort_into_folders_text),
        settings.sortIntoFolders,
        { change(SettingsChange(sortIntoFolders = it)) },
    )
    for (category in categories) {
        val endings = stringResource(R.string.endings_like, category.extensions.take(5).joinToString())
        val list = if (category.extensions.size > 5) endings else category.extensions.joinToString()
        TextRow(
            category.name,
            if (settings.sortIntoFolders) "${category.folder} · $list" else list,
            Modifier.clickable { edited = CategoryFields(category) },
        ) { Symbol(iconForCategory(category.id)) }
    }
    if (categories.size < MAX_CATEGORIES) {
        TextButton({ edited = CategoryFields.new() }, Modifier.padding(horizontal = 4.dp)) { Text(stringResource(R.string.add_category)) }
    }
    edited?.let { fields ->
        CategoryDialog(
            fields,
            isNew = categories.none { it.id == fields.id },
            onSave = { new ->
                edited = null
                val isKnown = categories.any { it.id == new.id }
                change(SettingsChange(categories = if (isKnown) categories.map { if (it.id == new.id) new else it } else categories + new))
            },
            onRemove = {
                edited = null
                change(SettingsChange(categories = categories.filter { it.id != fields.id }))
            },
            onDismiss = { edited = null },
        )
    }
}

@Composable
private fun CategoryDialog(fields: CategoryFields, isNew: Boolean, onSave: (Category) -> Unit, onRemove: () -> Unit, onDismiss: () -> Unit) {
    val name = rememberTextFieldState(fields.name)
    val folder = rememberTextFieldState(fields.folder)
    val endings = rememberTextFieldState(fields.extensions)
    val category = CategoryFields(fields.id, name.text.toString(), folder.text.toString(), endings.text.toString()).category()
    QuestionDialog(
        title = stringResource(if (isNew) R.string.new_category else R.string.category),
        confirm = stringResource(R.string.save),
        dismiss = stringResource(R.string.dismiss),
        onConfirm = { category?.let(onSave) },
        onDismiss = onDismiss,
        canConfirm = category != null,
    ) {
        OutlinedTextField(
            state = name,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.user_name)) },
            lineLimits = TextFieldLineLimits.SingleLine,
        )
        OutlinedTextField(
            state = folder,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.folder)) },
            supportingText = { Text(stringResource(R.string.category_folder_text)) },
            lineLimits = TextFieldLineLimits.SingleLine,
        )
        OutlinedTextField(
            state = endings,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.endings)) },
            placeholder = { Text("mp4 mkv") },
            supportingText = { Text(stringResource(R.string.endings_text)) },
            lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 4),
            keyboardOptions = linkKeyboard,
        )
        if (!isNew) TextButton(onRemove) { Text(stringResource(R.string.remove_category)) }
    }
}

@Composable
fun DownloadSettings(settings: Settings, change: (SettingsChange) -> Unit) = Section {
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
    SwitchRow(
        stringResource(R.string.unpack_archives),
        stringResource(R.string.unpack_text),
        settings.unpack,
        { change(SettingsChange(unpack = it)) },
    )
    if (settings.unpack) {
        SwitchRow(stringResource(R.string.delete_unpacked), null, settings.deleteUnpacked, { change(SettingsChange(deleteUnpacked = it)) })
    }
}

@Composable
fun SpeedSettings(settings: Settings, change: (SettingsChange) -> Unit) {
    Section {
        LimitRow(R.string.speed_limit, R.string.limit_speed_text, settings.speedLimit) { change(SettingsChange(speedLimit = it)) }
    }
    Section(R.string.slow_mode) {
        SwitchRow(
            stringResource(R.string.slow_now),
            stringResource(R.string.slow_mode_text),
            settings.slowNow,
            { change(SettingsChange(slowNow = it)) },
        )
        LimitRow(R.string.slow_limit, R.string.limit_speed_text, settings.slowLimit, canBeOff = false) { change(SettingsChange(slowLimit = it)) }
        TimeWindowRows(R.string.slow_hours, R.string.slow_hours_text, settings.slowHours) { change(SettingsChange(slowHours = it)) }
    }
    Section(R.string.hours_title) {
        TimeWindowRows(R.string.download_hours, R.string.download_hours_text, settings.downloadHours) {
            change(SettingsChange(downloadHours = it))
        }
        if (settings.downloadHours.isOn) ExactTimeNote(Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
    }
}

/** A switch, two times and the days on which they count. */
@Composable
private fun TimeWindowRows(@StringRes title: Int, @StringRes text: Int, window: TimeWindow, onChange: (TimeWindow) -> Unit) {
    SwitchRow(stringResource(title), stringResource(text), window.isOn, { onChange(window.copy(isOn = it)) })
    if (!window.isOn) return
    TimeRow(R.string.from, window.from, null) { onChange(window.copy(from = it)) }
    TimeRow(R.string.to, window.to, window.hint) { onChange(window.copy(to = it)) }
    val first = WeekFields.of(Language.locale).firstDayOfWeek
    FlowRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp), Arrangement.spacedBy(6.dp)) {
        for (day in (0L..6L).map(first::plus)) {
            val name = day.getDisplayName(TextStyle.FULL_STANDALONE, Language.locale)
            FilterChip(
                selected = day in window,
                onClick = { onChange(window.toggle(day)) },
                label = { Text(day.shortName(), Modifier.semantics { contentDescription = name }) },
            )
        }
    }
}

private fun DayOfWeek.shortName() = getDisplayName(TextStyle.SHORT_STANDALONE, Language.locale).take(2)

@Composable
private fun TimeRow(@StringRes label: Int, minutes: UShort, @StringRes hint: Int?, onChange: (UShort) -> Unit) {
    var choosing by rememberSaveable { mutableStateOf(false) }
    val time = LocalTime.ofSecondOfDay(minutes.toLong() * 60)
    TextRow(stringResource(label), hint?.let { stringResource(it) }, Modifier.clickable { choosing = true }) {
        Text(Moments.clock(LocalContext.current, time))
    }
    if (choosing) {
        TimeDialog(
            time,
            onConfirm = {
                choosing = false
                onChange((it.hour * 60 + it.minute).toUShort())
            },
            onDismiss = { choosing = false },
        )
    }
}

@Composable
fun NetworkSettings(app: App, settings: Settings, change: (SettingsChange) -> Unit) {
    val unmeteredOnly by app.preferences.unmeteredOnly.collectAsState()
    var editingProxy by rememberSaveable { mutableStateOf(false) }
    Section {
        SwitchRow(
            stringResource(R.string.wifi_only),
            stringResource(R.string.wifi_only_text),
            unmeteredOnly,
            app.preferences::setUnmeteredOnly,
        )
        TextRow(
            stringResource(R.string.proxy),
            if (settings.proxy.mode == ProxyMode.MANUAL) ProxyFields.of(settings.proxy).address else proxyMode(settings.proxy.mode),
            Modifier.clickable { editingProxy = true },
        )
    }
    LoginSettings(app)
    MirrorSettings(settings, change)
    if (editingProxy) {
        ProxyDialog(settings.proxy, onDismiss = { editingProxy = false }) {
            app.downloads.engine().updateSettings(SettingsChange(proxy = it))
        }
    }
}

@Composable
private fun proxyMode(mode: ProxyMode) = stringResource(
    when (mode) {
        ProxyMode.SYSTEM -> R.string.proxy_system
        ProxyMode.NONE -> R.string.none
        ProxyMode.MANUAL -> R.string.proxy_manual
    },
)

@Composable
private fun ProxyDialog(current: ProxySettings, onDismiss: () -> Unit, onConfirm: suspend (ProxySettings) -> Unit) {
    val start = remember { ProxyFields.of(current) }
    var mode by rememberSaveable { mutableStateOf(current.mode) }
    val address = rememberTextFieldState(start.address)
    val name = rememberTextFieldState(start.username)
    val password = remember { TextFieldState(start.password) }
    val bypass = rememberTextFieldState(start.bypass)
    var skipsLocal by rememberSaveable { mutableStateOf(start.skipsLocalNetwork) }
    val fields = ProxyFields(
        address.text.toString(),
        name.text.trim().toString(),
        password.text.toString(),
        bypass.text.toString(),
        skipsLocal,
    )
    val manual = fields.settings()
    // The engine keeps the address while another way is chosen.
    val chosen = if (mode == ProxyMode.MANUAL) manual else (manual ?: current).copy(mode = mode)
    FormDialog(
        stringResource(R.string.proxy),
        stringResource(R.string.apply),
        canConfirm = chosen != null,
        onDismiss,
        onConfirm = { chosen?.let { onConfirm(it) } },
    ) {
        Column(Modifier.selectableGroup()) {
            for (option in listOf(ProxyMode.SYSTEM, ProxyMode.NONE, ProxyMode.MANUAL)) RadioRow(proxyMode(option), option == mode) { mode = option }
        }
        if (mode != ProxyMode.MANUAL) return@FormDialog
        val wrong = address.text.isNotBlank() && manual == null
        OutlinedTextField(
            state = address,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.address)) },
            placeholder = { Text("socks5://proxy.example.org:1080") },
            isError = wrong,
            supportingText = { Text(stringResource(if (wrong) R.string.proxy_invalid else R.string.proxy_text)) },
            lineLimits = TextFieldLineLimits.SingleLine,
            keyboardOptions = linkKeyboard,
        )
        OutlinedTextField(
            state = name,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.optional_name)) },
            lineLimits = TextFieldLineLimits.SingleLine,
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
        )
        OutlinedSecureTextField(
            state = password,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.optional_password)) },
        )
        OutlinedTextField(
            state = bypass,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.bypass)) },
            placeholder = { Text("example.org, 10.0.0.1") },
            supportingText = { Text(stringResource(R.string.bypass_text)) },
            lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 3),
            keyboardOptions = linkKeyboard,
        )
        SwitchLine(stringResource(R.string.bypass_local), skipsLocal) { skipsLocal = it }
    }
}

@Composable
private fun LoginSettings(app: App) = Section(R.string.logins) {
    var version by remember { mutableStateOf(0) }
    val logins by produceState(emptyList<Login>(), version) {
        value = try {
            app.downloads.engine().logins()
        } catch (_: EngineException) {
            emptyList()
        }
    }
    var edited by remember { mutableStateOf<Login?>(null) }
    for (login in logins) {
        TextRow(login.host, login.username, Modifier.clickable { edited = login }) {
            SymbolButton(R.drawable.ic_delete, R.string.remove_login, onClick = {
                app.downloads.launch {
                    removeLogin(login.host)
                    version++
                }
            })
        }
    }
    if (logins.isEmpty()) TextRow(stringResource(R.string.no_logins), stringResource(R.string.no_logins_text))
    TextButton({ edited = Login("", "") }, Modifier.padding(horizontal = 4.dp)) { Text(stringResource(R.string.add_login)) }
    edited?.let { login ->
        LoginDialog(login.host, login.username, onDismiss = { edited = null }) { host, name, password ->
            val engine = app.downloads.engine()
            engine.setLogin(host, name, password)
            // The old one stays otherwise.
            if (login.host.isNotEmpty() && login.host != host) engine.removeLogin(login.host)
            version++
        }
    }
}

@Composable
private fun MirrorSettings(settings: Settings, change: (SettingsChange) -> Unit) = Section(R.string.section_mirrors) {
    var editing by rememberSaveable { mutableStateOf(false) }
    SwitchRow(
        stringResource(R.string.use_mirrors),
        stringResource(R.string.use_mirrors_text),
        settings.useMirrors,
        { change(SettingsChange(useMirrors = it)) },
    )
    TextRow(
        stringResource(R.string.github_proxies),
        listOf(shortAddresses(settings.githubProxies), stringResource(R.string.github_proxies_text)).joinToString("\n"),
        if (settings.useMirrors) Modifier.clickable { editing = true } else Modifier.alpha(0.5f),
    )
    if (editing) {
        AddressesDialog(
            stringResource(R.string.github_proxies),
            stringResource(R.string.proxies_explanation),
            settings.githubProxies,
            onConfirm = {
                editing = false
                change(SettingsChange(githubProxies = it))
            },
            onDismiss = { editing = false },
        )
    }
}

@Composable
private fun shortAddresses(addresses: List<String>) =
    if (addresses.isEmpty()) stringResource(R.string.none) else addresses.joinToString { it.substringAfter("://") }

@Composable
fun TorrentSettings(settings: Settings, change: (SettingsChange) -> Unit) {
    var seeding by rememberSaveable { mutableStateOf(false) }
    var port by rememberSaveable { mutableStateOf(false) }
    var lists by rememberSaveable { mutableStateOf(false) }
    Section {
        LimitRow(R.string.upload_limit, R.string.upload_limit_text, settings.uploadLimit) { change(SettingsChange(uploadLimit = it)) }
        TextRow(
            stringResource(R.string.seeding_title),
            listOf(seedingText(settings.seedRatio.toInt()), stringResource(R.string.seeding_text)).joinToString("\n"),
            Modifier.clickable { seeding = true },
        )
        TextRow(
            stringResource(R.string.torrent_port),
            listOf(
                if (settings.torrentPort.toInt() == 0) stringResource(R.string.automatic) else settings.torrentPort.toString(),
                stringResource(R.string.torrent_port_text),
            ).joinToString("\n"),
            Modifier.clickable { port = true },
        )
        SwitchRow(
            stringResource(R.string.torrent_upnp),
            stringResource(R.string.torrent_upnp_text),
            settings.torrentUpnp,
            { change(SettingsChange(torrentUpnp = it)) },
        )
    }
    Section(R.string.trackers) {
        SwitchRow(
            stringResource(R.string.extra_trackers),
            stringResource(R.string.extra_trackers_text),
            settings.extraTrackers,
            { change(SettingsChange(extraTrackers = it)) },
        )
        if (settings.extraTrackers) {
            TextRow(stringResource(R.string.tracker_lists), shortAddresses(settings.trackerLists), Modifier.clickable { lists = true })
        }
    }
    if (lists) {
        AddressesDialog(
            stringResource(R.string.tracker_lists),
            stringResource(R.string.tracker_lists_text),
            settings.trackerLists,
            onConfirm = {
                lists = false
                change(SettingsChange(trackerLists = it))
            },
            onDismiss = { lists = false },
        )
    }
    if (seeding) {
        val current = settings.seedRatio.toInt()
        ChoiceDialog(
            stringResource(R.string.seeding_title),
            // A value set elsewhere stays among the choices.
            (listOf(0, 100, 200, 500) + current).distinct().sorted().map { it to seedingText(it) },
            current,
            onConfirm = {
                seeding = false
                change(SettingsChange(seedRatio = it.toUInt()))
            },
            onDismiss = { seeding = false },
        )
    }
    if (port) {
        PortDialog(
            settings.torrentPort.toInt(),
            onConfirm = {
                port = false
                change(SettingsChange(torrentPort = it.toUShort()))
            },
            onDismiss = { port = false },
        )
    }
}

@Composable
private fun seedingText(percent: Int) = when {
    percent == 0 -> stringResource(R.string.seed_never)
    percent == 100 -> stringResource(R.string.seed_once)
    percent % 100 == 0 -> stringResource(R.string.seed_times, percent / 100)
    else -> stringResource(R.string.seed_percent, percent)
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
fun About() {
    val context = LocalContext.current
    fun open(link: String) = runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, link.toUri())) }
    TextRow(stringResource(R.string.version), BuildConfig.VERSION_NAME)
    TextRow(stringResource(R.string.source_code), WEBSITE.removePrefix("https://"), Modifier.clickable { open(WEBSITE) }) {
        Symbol(R.drawable.ic_open_in_new)
    }
}

@Composable
fun LicenseList(app: App, onOpen: (Licenses) -> Unit) {
    for (licenses in Licenses.entries) {
        if (licenses.ofProgram && !app.downloads.fetchesVideos) continue
        TextRow(stringResource(licenses.project), stringResource(licenses.license), Modifier.clickable { onOpen(licenses) }) {
            Symbol(R.drawable.ic_chevron_right)
        }
    }
}
