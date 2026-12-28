package io.github.habibium.libredownloadmanager.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.App
import io.github.habibium.libredownloadmanager.Format
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.MediaSettings
import io.github.habibium.libredownloadmanager.engine.MediaTool
import io.github.habibium.libredownloadmanager.engine.MediaTools
import io.github.habibium.libredownloadmanager.playsEverywhere
import io.github.habibium.libredownloadmanager.qualities
import io.github.habibium.libredownloadmanager.quality
import io.github.habibium.libredownloadmanager.with
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay

/** What the form suggests, and what counts for videos that are added together. */
@Composable
fun VideoSettings(app: App, media: MediaSettings, onChange: (MediaSettings) -> Unit) {
    var choosing by rememberSaveable { mutableStateOf(false) }
    var editing by rememberSaveable { mutableStateOf(false) }
    Section {
        TextRow(stringResource(R.string.quality), nameOf(media.quality), Modifier.clickable { choosing = true })
        if (media.quality.hasPicture) {
            SwitchRow(
                stringResource(R.string.plays_everywhere),
                stringResource(R.string.plays_everywhere_text),
                media.playsEverywhere,
                { onChange(media.with(media.quality, it)) },
            )
            TextRow(
                stringResource(R.string.subtitles),
                media.subtitles.joinToString().ifEmpty { stringResource(R.string.none) },
                Modifier.clickable { editing = true },
            )
        }
    }
    Programs(app, media, onChange)
    if (choosing) {
        ChoiceDialog(
            stringResource(R.string.quality),
            media.qualities.map { it to nameOf(it) },
            media.quality,
            onConfirm = {
                choosing = false
                onChange(media.with(it))
            },
            onDismiss = { choosing = false },
        )
    }
    if (editing) {
        LanguagesDialog(
            media.subtitles,
            onConfirm = {
                editing = false
                onChange(media.copy(subtitles = it))
            },
            onDismiss = { editing = false },
        )
    }
}

@Composable
private fun LanguagesDialog(languages: List<String>, onConfirm: (List<String>) -> Unit, onDismiss: () -> Unit) {
    val text = rememberTextFieldState(languages.joinToString())
    val entered = text.text.split(',', ' ', ';').map(String::trim).filter(String::isNotEmpty).distinct()
    val valid = entered.all { Regex("[A-Za-z0-9-]{2,20}").matches(it) }
    QuestionDialog(
        title = stringResource(R.string.subtitles),
        confirm = stringResource(R.string.apply),
        dismiss = stringResource(R.string.dismiss),
        onConfirm = { onConfirm(entered) },
        onDismiss = onDismiss,
        canConfirm = valid,
    ) {
        OutlinedTextField(
            state = text,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.languages)) },
            placeholder = { Text("en, de") },
            isError = !valid,
            supportingText = { Text(stringResource(R.string.languages_text)) },
            lineLimits = TextFieldLineLimits.SingleLine,
            keyboardOptions = linkKeyboard,
        )
    }
}

/** They came with the app. Only yt-dlp changes so often that the engine gets newer ones. */
@Composable
private fun Programs(app: App, media: MediaSettings, onChange: (MediaSettings) -> Unit) = Section(R.string.video_programs) {
    var tools by remember { mutableStateOf<MediaTools?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var round by remember { mutableIntStateOf(0) }
    suspend fun ask(what: suspend () -> MediaTools) {
        problem = null
        try {
            tools = what()
        } catch (error: EngineException) {
            problem = error.message
        }
        round++
    }
    LaunchedEffect(round) {
        do {
            tools = try {
                app.downloads.engine().mediaTools()
            } catch (_: EngineException) {
                null
            }
            delay(1.seconds)
        } while (tools?.progress != null)
    }
    val known = tools
    if (known == null) {
        CircularProgressIndicator(Modifier.padding(16.dp))
        return@Section
    }
    for (tool in known.tools) TextRow(tool.name, describe(tool)) { Text(tool.version.orEmpty()) }
    known.progress?.let { LinearProgressIndicator({ it.toFloat() }, Modifier.fillMaxWidth().padding(16.dp)) }
    (problem ?: known.error)?.let {
        Text(it, Modifier.padding(horizontal = 16.dp), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
    }
    if (known.downloadSize > 0uL && known.progress == null) {
        TextButton({ app.downloads.launch { ask { installMediaTools() } } }, Modifier.padding(horizontal = 4.dp)) {
            Text(stringResource(R.string.update_programs, Format.size(known.downloadSize)).keepUnits())
        }
    }
    SwitchRow(
        stringResource(R.string.keep_updated),
        stringResource(R.string.keep_updated_text),
        media.updateTools,
        { onChange(media.copy(updateTools = it)) },
    )
}

private fun describe(tool: MediaTool) = listOfNotNull(tool.purpose, tool.note).filter(String::isNotEmpty)
    .joinToString(". ") { it.replaceFirstChar(Char::titlecase) }
