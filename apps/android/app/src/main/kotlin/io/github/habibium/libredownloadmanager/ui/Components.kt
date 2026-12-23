package io.github.habibium.libredownloadmanager.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.ButtonGroupDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.ToggleButton
import androidx.compose.material3.ToggleButtonDefaults
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.intl.LocaleList
import androidx.compose.ui.text.style.Hyphens
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.R
import io.github.habibium.libredownloadmanager.SpeedLimit
import io.github.habibium.libredownloadmanager.engine.DownloadState

@Composable
fun Symbol(@DrawableRes icon: Int, modifier: Modifier = Modifier, description: String? = null) {
    Icon(painterResource(icon), description, modifier)
}

@Composable
fun SymbolButton(
    @DrawableRes icon: Int,
    @StringRes label: Int,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    IconButton(onClick, modifier, enabled) { Symbol(icon, description = stringResource(label)) }
}

/** Pages are a shade darker than the cards on them. */
val pageColor: Color @Composable get() = MaterialTheme.colorScheme.surfaceContainer
val cardColor: Color @Composable get() = MaterialTheme.colorScheme.surfaceBright

/** The bar of a page whose content scrolls below it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun pageBarColors() = TopAppBarDefaults.topAppBarColors(containerColor = pageColor, scrolledContainerColor = pageColor)

@Composable
fun Card(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Surface(modifier.fillMaxWidth(), shape = MaterialTheme.shapes.extraLarge, color = cardColor) {
        Column(Modifier.padding(20.dp), Arrangement.spacedBy(12.dp), content = content)
    }
}

/** A title and, beside or below it, what the chart under it shows in figures. */
@Composable
fun Heading(title: String, modifier: Modifier = Modifier, figures: String? = null) {
    FlowRow(
        modifier.fillMaxWidth(),
        Arrangement.spacedBy(12.dp),
        itemVerticalAlignment = Alignment.Bottom,
    ) {
        Text(title, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)
        if (!figures.isNullOrEmpty()) {
            Text(
                figures.keepUnits(),
                Modifier.spoken(figures),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** A figure with its name, as in "Average 13.8 MB/s". */
@Composable
fun Figure(name: String, value: String, modifier: Modifier = Modifier) {
    Column(modifier.semantics(mergeDescendants = true) {}) {
        Text(name, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value.keepUnits(), Modifier.spoken(value), style = MaterialTheme.typography.titleMedium)
    }
}

@Composable
fun Note(text: String) = Text(
    text.keepUnits(),
    Modifier.spoken(text),
    style = MaterialTheme.typography.bodyMedium,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
)

/** One of a few choices that are all visible. */
@Composable
fun <T> Choices(options: List<Pair<T, String>>, selected: T, onSelect: (T) -> Unit, modifier: Modifier = Modifier) {
    val scrolls = LocalDensity.current.fontScale >= 1.3f
    Row(
        modifier.fillMaxWidth().then(if (scrolls) Modifier.horizontalScroll(rememberScrollState()) else Modifier).selectableGroup(),
        Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween),
    ) {
        options.forEachIndexed { index, (option, label) ->
            ToggleButton(
                checked = option == selected,
                onCheckedChange = { onSelect(option) },
                modifier = (if (scrolls) Modifier else Modifier.weight(1f)).semantics { role = Role.RadioButton },
                colors = ToggleButtonDefaults.colors(containerColor = MaterialTheme.colorScheme.surfaceContainerHighest),
                shapes = when (index) {
                    0 -> ButtonGroupDefaults.connectedLeadingButtonShapes()
                    options.lastIndex -> ButtonGroupDefaults.connectedTrailingButtonShapes()
                    else -> ButtonGroupDefaults.connectedMiddleButtonShapes()
                },
            ) { Text(label, maxLines = 1) }
        }
    }
}

/** Like a phone on its side, where a keyboard leaves little more than the height of one field. */
val isWindowLow: Boolean
    @Composable get() = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.height.toDp() } < 480.dp

/** Keeps "5.0 GB/s" on one line. */
fun String.keepUnits() = replace(numberBeforeUnit, "\u00a0").replace("B/s", "B/\u2060s")

/** For screen readers, which may stumble over the invisible characters of [keepUnits]. */
fun Modifier.spoken(text: String) = semantics { contentDescription = text }

private val numberBeforeUnit = Regex("(?<=[0-9]) (?=[A-Za-z])")

/** Colour is for what moves. */
@Composable
fun progressColor(state: DownloadState) = MaterialTheme.colorScheme.run { if (state.isRunning) primary else outline }

/** An icon that only illustrates the text beside or below it. */
@Composable
fun RoundIcon(
    @DrawableRes icon: Int,
    size: Dp,
    modifier: Modifier = Modifier,
    color: Color = MaterialTheme.colorScheme.secondaryContainer,
) {
    Surface(
        modifier = modifier.size(size),
        shape = CircleShape,
        color = color,
    ) {
        Box(contentAlignment = Alignment.Center) { Symbol(icon, modifier = Modifier.size(size * 0.55f)) }
    }
}

/** For names of files. They break after a hyphen, but words are never divided, because no language is given. */
fun TextStyle.asName() = copy(hyphens = Hyphens.Auto, localeList = LocaleList("und"))

/** A title with an explanation, as wide as the content next to [trailing]. */
@Composable
fun TextRow(
    title: String,
    text: String?,
    modifier: Modifier = Modifier,
    trailing: @Composable () -> Unit = {},
) {
    Row(
        modifier = modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f).padding(end = 16.dp)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            if (!text.isNullOrEmpty()) {
                Text(
                    text,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        trailing()
    }
}

@Composable
fun SwitchRow(title: String, text: String?, checked: Boolean, onChange: (Boolean) -> Unit, modifier: Modifier = Modifier) {
    TextRow(title, text, modifier.toggleable(checked, role = Role.Switch, onValueChange = onChange)) {
        Switch(checked, onCheckedChange = null)
    }
}

@Composable
fun SpeedField(state: TextFieldState, showError: Boolean, modifier: Modifier = Modifier) {
    val invalid = showError && SpeedLimit.parse(state.text.toString()) == null
    OutlinedTextField(
        state = state,
        modifier = modifier.fillMaxWidth(),
        label = { Text(stringResource(R.string.maximum)) },
        suffix = { Text(stringResource(R.string.megabytes_per_second)) },
        isError = invalid,
        supportingText = if (invalid) {
            { Text(stringResource(R.string.speed_invalid)) }
        } else {
            null
        },
        lineLimits = TextFieldLineLimits.SingleLine,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
    )
}
