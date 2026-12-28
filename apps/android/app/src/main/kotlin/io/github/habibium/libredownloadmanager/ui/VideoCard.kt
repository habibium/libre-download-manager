package io.github.habibium.libredownloadmanager.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.Base64
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.selection.triStateToggleable
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TriStateCheckbox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.Format
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.VideoDraft
import io.github.habibium.libredownloadmanager.VideoQuality
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.MediaPreview
import io.github.habibium.libredownloadmanager.name
import io.github.habibium.libredownloadmanager.reason
import io.github.habibium.libredownloadmanager.title
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The video or list of videos behind the link, and what can be chosen about it. */
@Composable
fun VideoCard(
    video: VideoDraft,
    /** Without knowing what there is. */
    canBeAdded: Boolean,
    onSubtitles: () -> Unit,
    onEntries: () -> Unit,
) = Surface(
    shape = MaterialTheme.shapes.large,
    color = MaterialTheme.colorScheme.surfaceContainerHighest,
) {
    when (val progress = video.progress) {
        VideoDraft.Progress.Looking -> Row(
            Modifier.fillMaxWidth().padding(16.dp).semantics { liveRegion = LiveRegionMode.Polite },
            Arrangement.spacedBy(16.dp),
            Alignment.CenterVertically,
        ) {
            CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
            Column {
                Text(stringResource(R.string.looking_for_video), style = MaterialTheme.typography.bodyLarge)
                if (canBeAdded) Note(stringResource(R.string.looking_text))
            }
        }
        is VideoDraft.Progress.Failed -> Failure(progress.error, video::lookAgain)
        is VideoDraft.Progress.Ready -> Column(Modifier.padding(vertical = 8.dp)) {
            Header(progress.preview)
            Choices(video, progress.preview, onSubtitles, onEntries)
        }
    }
}

@Composable
private fun Failure(error: EngineException, onRetry: () -> Unit) = Column(
    Modifier.fillMaxWidth().padding(16.dp).semantics { liveRegion = LiveRegionMode.Polite },
    Arrangement.spacedBy(8.dp),
) {
    val nothing = error is EngineException.NoMedia
    // The engine advises to use the browser with its extension, which phones do not have.
    val wantsProof = "not a robot" in error.reason
    Text(
        if (wantsProof) stringResource(R.string.wants_proof) else error.reason,
        color = if (nothing) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.error,
        style = MaterialTheme.typography.bodyLarge,
    )
    if (nothing) Note(stringResource(R.string.add_saves_page))
    if (wantsProof) {
        Note(stringResource(R.string.wants_proof_text))
    } else if (error is EngineException.NeedsLogin) {
        Note(stringResource(R.string.video_needs_login))
    }
    if (!nothing) TextButton(onRetry, Modifier.align(Alignment.End)) { Text(stringResource(R.string.try_again)) }
}

@Composable
private fun Header(preview: MediaPreview) = Row(
    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
    Arrangement.spacedBy(16.dp),
) {
    val picture by produceState<Bitmap?>(null, preview) {
        value = withContext(Dispatchers.Default) { preview.thumbnail?.let(::decode) }
    }
    Box(
        Modifier.width(112.dp).aspectRatio(16f / 9f).clip(MaterialTheme.shapes.small).background(MaterialTheme.colorScheme.surfaceContainer),
        Alignment.Center,
    ) {
        val image = picture
        if (image != null) {
            Image(image.asImageBitmap(), contentDescription = null, Modifier.fillMaxWidth(), contentScale = ContentScale.Crop)
        } else {
            Symbol(R.drawable.ic_movie)
        }
    }
    Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
        Text(preview.title, maxLines = 3, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
        val length = when {
            preview.entries.isNotEmpty() -> null
            preview.isLive -> stringResource(R.string.live_now)
            else -> preview.duration?.let { Format.playingTime(it.toLong()) }
        }
        Text(
            listOf(preview.author, preview.site, length).filterNot { it.isNullOrEmpty() }.joinToString(" · "),
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/** From a stranger, so it is made small before it takes up memory. */
private fun decode(base64: String): Bitmap? {
    val bytes = try {
        Base64.decode(base64, Base64.DEFAULT)
    } catch (_: IllegalArgumentException) {
        return null
    }
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
    options.inSampleSize = Integer.highestOneBit((maxOf(options.outWidth, options.outHeight) / 480).coerceAtLeast(1))
    options.inJustDecodeBounds = false
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
}

@Composable
private fun Choices(video: VideoDraft, preview: MediaPreview, onSubtitles: () -> Unit, onEntries: () -> Unit) {
    var choosing by rememberSaveable { mutableStateOf(false) }
    if (video.isList) {
        val (chosen, all) = video.chosen.size to preview.entries.size
        TextRow(
            stringResource(R.string.which_videos),
            pluralStringResource(R.plurals.videos_chosen, all, chosen, all),
            Modifier.clickable(onClick = onEntries),
        ) { Symbol(R.drawable.ic_chevron_right) }
    }
    TextRow(stringResource(R.string.quality), nameOf(video.quality, preview), Modifier.clickable { choosing = true }) {
        Symbol(R.drawable.ic_expand_more)
    }
    if (video.quality.hasPicture) {
        SwitchRow(
            stringResource(R.string.plays_everywhere),
            stringResource(R.string.plays_everywhere_text),
            video.playsEverywhere,
            { video.playsEverywhere = it },
        )
        if (preview.subtitles.isNotEmpty()) {
            val names = preview.subtitles.filter { it.language in video.subtitles }.map { it.title }
            TextRow(
                stringResource(R.string.subtitles),
                when {
                    names.isEmpty() -> stringResource(R.string.none)
                    names.size <= 2 -> names.joinToString()
                    else -> stringResource(R.string.and_others, names.first(), names.size - 1)
                },
                Modifier.clickable(onClick = onSubtitles),
            ) { Symbol(R.drawable.ic_chevron_right) }
        }
    }
    if (choosing) {
        ChoiceDialog(
            stringResource(R.string.quality),
            video.qualities.map { it to nameOf(it, preview) },
            video.quality,
            onConfirm = {
                choosing = false
                video.quality = it
            },
            onDismiss = { choosing = false },
        )
    }
}

/** "1080p · 310 MB", as far as that is known. */
@Composable
private fun nameOf(quality: VideoQuality, preview: MediaPreview): String {
    val general = nameOf(quality)
    if (preview.entries.isNotEmpty()) return general
    val (name, size) = when (quality) {
        is VideoQuality.Height -> preview.qualities.find { it.height == quality.lines }?.let { it.name to it.size } ?: (general to null)
        VideoQuality.Sound -> general to preview.audioSize
        else -> general to null
    }
    return (if (size == null || size == 0uL) name else "$name · ${Format.size(size)}").keepUnits()
}

/** Without sizes, for settings and lists of videos. */
@Composable
fun nameOf(quality: VideoQuality) = when (quality) {
    VideoQuality.Best -> stringResource(R.string.quality_best)
    is VideoQuality.Height -> stringResource(R.string.quality_up_to, quality.lines.toInt())
    VideoQuality.Sound -> stringResource(R.string.sound_only)
    VideoQuality.Mp3 -> stringResource(R.string.sound_mp3)
}

/** Some videos have more than a hundred. */
@Composable
fun ColumnScope.SubtitleList(video: VideoDraft, onDone: () -> Unit) {
    val search = rememberTextFieldState()
    val all = video.preview?.subtitles.orEmpty()
    val wanted = search.text.trim().toString()
    val shown = all.filter { it.title.contains(wanted, ignoreCase = true) || it.language.contains(wanted, ignoreCase = true) }
    BackHandler(onBack = onDone)
    DetourTitle(stringResource(R.string.subtitles), onDone)
    if (all.size > 12) {
        OutlinedTextField(
            state = search,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 24.dp),
            label = { Text(stringResource(R.string.search)) },
            leadingIcon = { Symbol(R.drawable.ic_search) },
            lineLimits = TextFieldLineLimits.SingleLine,
        )
    }
    LazyColumn(Modifier.weight(1f, fill = false).padding(horizontal = 12.dp)) {
        items(shown) { subtitle ->
            CheckRow(
                subtitle.title,
                stringResource(R.string.automatic_subtitle).takeIf { subtitle.isAutomatic },
                subtitle.language in video.subtitles,
            ) { video.toggle(subtitle) }
        }
    }
    DoneButton(onDone)
}

/** The videos of a list. */
@Composable
fun ColumnScope.EntryList(video: VideoDraft, onDone: () -> Unit) {
    val entries = video.preview?.entries.orEmpty()
    BackHandler(onBack = onDone)
    DetourTitle(stringResource(R.string.which_videos), onDone)
    val state = when (video.chosen.size) {
        entries.size -> ToggleableState.On
        0 -> ToggleableState.Off
        else -> ToggleableState.Indeterminate
    }
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 12.dp).heightIn(min = 48.dp)
            .triStateToggleable(state, role = Role.Checkbox) {
                video.chosen = if (state == ToggleableState.On) emptySet() else entries.indices.toSet()
            }
            .padding(horizontal = 12.dp),
        Arrangement.spacedBy(16.dp),
        Alignment.CenterVertically,
    ) {
        TriStateCheckbox(state, onClick = null)
        Text(
            pluralStringResource(R.plurals.videos_chosen, entries.size, video.chosen.size, entries.size),
            style = MaterialTheme.typography.titleSmall,
        )
    }
    LazyColumn(Modifier.weight(1f, fill = false).padding(horizontal = 12.dp)) {
        itemsIndexed(entries) { index, entry ->
            CheckRow(entry.title, entry.duration?.let { Format.playingTime(it.toLong()) }, index in video.chosen) { video.toggle(index) }
        }
    }
    DoneButton(onDone, enabled = video.chosen.isNotEmpty())
}

@Composable
private fun CheckRow(title: String, text: String?, checked: Boolean, onToggle: () -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(checked, role = Role.Checkbox, onValueChange = { onToggle() })
        .padding(horizontal = 12.dp, vertical = 6.dp),
    Arrangement.spacedBy(16.dp),
    Alignment.CenterVertically,
) {
    Checkbox(checked, onCheckedChange = null)
    Text(title, Modifier.weight(1f), maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyLarge)
    if (text != null) Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun DoneButton(onDone: () -> Unit, enabled: Boolean = true) =
    Row(Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 16.dp), Arrangement.End) {
        Button(onDone, enabled = enabled) { Text(stringResource(R.string.done)) }
    }
