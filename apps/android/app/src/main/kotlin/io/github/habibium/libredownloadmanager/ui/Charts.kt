package io.github.habibium.libredownloadmanager.ui

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.CacheDrawScope
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.isSpecified
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.ChartData
import io.github.habibium.libredownloadmanager.Day
import io.github.habibium.libredownloadmanager.Format
import io.github.habibium.libredownloadmanager.R
import kotlin.math.roundToInt

// All charts of the app. They redraw when a new sample arrives, once a second at most, and never in between.
// They are worked out from left to right; where one reads the other way, [plotted] and [label] mirror them.

/** The colours every chart shares. Text never has the colour of the data. */
@Immutable
private data class ChartColors(val grid: Color, val text: Color, val ground: Color, val background: Color)

@Composable
private fun chartColors(background: Color) = MaterialTheme.colorScheme.run {
    ChartColors(grid = outlineVariant, text = onSurfaceVariant, ground = ground, background = background)
}

/** For what is empty. The theme has no colour that stands out from a card just a little in light and dark alike. */
private val ground: Color
    @Composable get() = lerp(cardColor, MaterialTheme.colorScheme.onSurface, 0.12f)

/** For what is sent. */
val uploadColor: Color
    @Composable get() = MaterialTheme.colorScheme.run { partnerOf(primary, dark = surface.luminance() < 0.5f) }

/** Stays apart from every accent colour of the system, also with colour blindness. The theme's own third colour does not. */
private fun partnerOf(accent: Color, dark: Boolean): Color {
    val hsv = FloatArray(3).also { android.graphics.Color.colorToHSV(accent.toArgb(), it) }
    val cool = hsv[0] in 170f..315f
    return Color(
        when {
            cool -> if (dark) 0xFFFFA348 else 0xFFC64600
            else -> if (dark) 0xFF78AEED else 0xFF1A5FB4
        },
    )
}

/** Whatever [draw] draws, mirrored where one reads from right to left. Not for text. */
private inline fun DrawScope.plotted(draw: DrawScope.() -> Unit) =
    if (layoutDirection == LayoutDirection.Rtl) scale(-1f, 1f) { draw() } else draw()

private fun DrawScope.label(text: TextLayoutResult, color: Color, at: Offset) =
    drawText(text, color, if (layoutDirection == LayoutDirection.Rtl) Offset(size.width - at.x - text.size.width, at.y) else at)

/** The plot without its labels. */
private class Plot(val left: Float, val top: Float, val right: Float, val bottom: Float) {
    val width get() = right - left
    val height get() = bottom - top
}

private class AxisLabel(val y: Float, val text: TextLayoutResult)

/** The vertical axis with its round end and half of it, and the plot that remains. */
private class Axis(scope: CacheDrawScope, measurer: TextMeasurer, style: TextStyle, top: Long, unit: String, below: Float) {
    val plot: Plot
    val labels: List<AxisLabel>
    /** The labels are above their lines instead of beside the plot. */
    val inside: Boolean

    init {
        with(scope) {
            val texts = listOf(top, top / 2).map { measurer.measure(Format.round(it) + unit, style, maxLines = 1) }
            val widest = texts.maxOf { it.size.width } + 8.dp.toPx()
            // Large text would leave no room for the curve beside it.
            inside = widest > size.width * 0.28f
            val textHeight = texts[0].size.height.toFloat()
            plot = Plot(
                left = if (inside) 0f else widest,
                top = if (inside) textHeight else textHeight / 2,
                right = size.width - 6.dp.toPx(),
                bottom = size.height - below,
            )
            labels = texts.mapIndexed { index, text -> AxisLabel(plot.top + plot.height / 2 * index, text) }
        }
    }

    fun draw(scope: DrawScope, colors: ChartColors) = with(scope) {
        plotted {
            for (y in labels.map { it.y } + plot.bottom) drawLine(colors.grid, Offset(plot.left, y), Offset(size.width, y), 1.dp.toPx())
        }
        for (label in labels) {
            val y = if (inside) label.y - label.text.size.height else label.y - label.text.size.height / 2
            label(label.text, colors.text, Offset(0f, y))
        }
    }
}

/**
 * Speeds in figures and as a graph. While a finger is on the graph, the first figure tells what it points at.
 * [now] is null for what does not run, which has no graph either. [otherwise] stands in for an empty one.
 */
@Composable
fun SpeedPanel(
    title: String,
    now: Long?,
    samples: LongArray,
    figures: List<Pair<String, String>>,
    color: Color,
    description: String,
    height: Dp = 148.dp,
    limit: Long = 0,
    otherwise: String? = null,
) = Card {
    var age by remember { mutableStateOf<Int?>(null) }
    val pointed = age?.takeIf { it < samples.size }
    val ago = stringResource(R.string.ago)
    fun agoText(seconds: Int) = ago.format(Format.duration(seconds.toLong()))
    Heading(title)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (now != null) {
            val name = if (pointed == null) stringResource(R.string.now) else agoText(pointed)
            Figure(name, Format.speed(if (pointed == null) now else samples[samples.size - 1 - pointed]))
        }
        for ((name, value) in figures) Figure(name, value)
    }
    if (now != null && samples.any { it > 0 }) {
        SpeedChart(
            samples = samples,
            color = color,
            background = cardColor,
            description = description,
            startLabel = ::agoText,
            nowLabel = stringResource(R.string.now_axis),
            height = height,
            limit = limit,
            limitLabel = stringResource(R.string.limit_label, Format.speed(limit)),
            scrubbedAge = pointed,
            onScrub = { age = it },
        )
    } else if (otherwise != null) {
        Note(otherwise)
    }
}

/**
 * Speed over time. [samples] has one value per second, the latest last. [onScrub] gets the age in seconds of
 * the sample under the finger, or null when it is lifted.
 */
@Composable
private fun SpeedChart(
    samples: LongArray,
    color: Color,
    background: Color,
    description: String,
    startLabel: (seconds: Int) -> String,
    nowLabel: String,
    height: Dp,
    limit: Long,
    limitLabel: String,
    scrubbedAge: Int?,
    onScrub: (Int?) -> Unit,
    modifier: Modifier = Modifier,
) {
    val measurer = rememberTextMeasurer()
    val direction = LocalLayoutDirection.current
    val style = MaterialTheme.typography.labelSmall
    val colors = chartColors(background)
    val window = ChartData.window(samples.size)
    val scrub by rememberUpdatedState(onScrub)
    val count by rememberUpdatedState(samples.size)
    val seconds by rememberUpdatedState(window)
    // The horizontal bounds of the plot as it was drawn last, for the finger to find the samples.
    val drawn = remember { floatArrayOf(0f, 1f) }
    Spacer(
        modifier
            .fillMaxWidth()
            .height(height * LocalDensity.current.fontScale.coerceIn(1f, 1.4f))
            .semantics { contentDescription = description }
            .pointerInput(direction) {
                fun ageAt(x: Float): Int? {
                    val age = ((drawn[1] - x) / (drawn[1] - drawn[0]) * (seconds - 1)).roundToInt()
                    return if (count == 0) null else age.coerceIn(0, count - 1)
                }
                trackFinger(direction) { at -> scrub(at?.let { ageAt(it.x) }) }
            }
            .drawWithCache {
                val peak = samples.maxOrNull() ?: 0
                val top = ChartData.speedTop(peak, limit)
                val start = measurer.measure(startLabel(window), style, maxLines = 1)
                val now = measurer.measure(nowLabel, style, maxLines = 1)
                val axis = Axis(this, measurer, style, top, "/s", below = start.size.height + 4.dp.toPx())
                val plot = axis.plot
                drawn[0] = plot.left
                drawn[1] = plot.right
                fun x(age: Int) = plot.right - plot.width * age / (window - 1)
                fun y(value: Long) = plot.bottom - (plot.height * (value.toDouble() / top)).toFloat()
                val line = linePath(samples, ::x, ::y)
                val area = areaPath(line, samples.size, ::x, plot.bottom)
                val limitText = measurer.measure(limitLabel, style, maxLines = 1)
                val dashes = PathEffect.dashPathEffect(floatArrayOf(6.dp.toPx(), 4.dp.toPx()))
                onDrawBehind {
                    axis.draw(this, colors)
                    plotted { drawPath(area, color, alpha = 0.16f) }
                    if (ChartData.showsLimit(peak, limit)) {
                        val y = y(limit)
                        plotted { drawLine(colors.text, Offset(plot.left, y), Offset(size.width, y), 1.5.dp.toPx(), pathEffect = dashes) }
                        val above = y - limitText.size.height - 2.dp.toPx()
                        val place = if (above >= 0) above else y + 2.dp.toPx()
                        // Beside the axis, away from the newest values.
                        val x = if (axis.inside) size.width - limitText.size.width else plot.left + 4.dp.toPx()
                        label(limitText, colors.text, Offset(x, place))
                    }
                    plotted {
                        drawPath(line, color, style = Stroke(2.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
                        val age = scrubbedAge?.coerceAtMost(samples.size - 1)
                        if (age != null && age >= 0) {
                            drawLine(colors.text, Offset(x(age), plot.top), Offset(x(age), plot.bottom), 1.dp.toPx())
                        }
                        if (samples.isNotEmpty()) {
                            val marked = age?.coerceAtLeast(0) ?: 0
                            dot(Offset(x(marked), y(samples[samples.size - 1 - marked])), color, colors.background)
                        }
                    }
                    label(start, colors.text, Offset(plot.left, size.height - start.size.height))
                    label(now, colors.text, Offset(size.width - now.size.width, size.height - now.size.height))
                }
            },
    )
}

/** Where the finger would be if nothing was mirrored. */
private fun PointerInputScope.plotted(at: Offset, direction: LayoutDirection) =
    if (direction == LayoutDirection.Rtl) Offset(size.width - at.x, at.y) else at

/** Follows a finger that rests or moves sideways, so that the page still scrolls. Null once it is lifted. */
private suspend fun PointerInputScope.trackFinger(direction: LayoutDirection, onMove: (Offset?) -> Unit) = awaitEachGesture {
    val down = awaitFirstDown(requireUnconsumed = false)
    onMove(plotted(down.position, direction))
    val drag = awaitHorizontalTouchSlopOrCancellation(down.id) { change, _ -> change.consume() }
    if (drag != null) {
        horizontalDrag(drag.id) { change ->
            onMove(plotted(change.position, direction))
            change.consume()
        }
    }
    onMove(null)
}

/** The last minute without axes, for the figure next to it. */
@Composable
fun Sparkline(samples: LongArray, color: Color, modifier: Modifier = Modifier) {
    Spacer(
        modifier.drawWithCache {
            val recent = if (samples.size > 60) samples.copyOfRange(samples.size - 60, samples.size) else samples
            val top = (recent.maxOrNull() ?: 0).coerceAtLeast(1000)
            val inset = 2.dp.toPx()
            fun x(age: Int) = size.width - inset - (size.width - 2 * inset) * age / 59
            fun y(value: Long) = size.height - inset - ((size.height - 2 * inset) * (value.toDouble() / top)).toFloat()
            val line = linePath(recent, ::x, ::y)
            val area = areaPath(line, recent.size, ::x, size.height)
            onDrawBehind {
                plotted {
                    drawPath(area, color, alpha = 0.16f)
                    drawPath(line, color, style = Stroke(2.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
                }
            }
        },
    )
}

/** Straight from sample to sample. Smoothing would invent speeds. */
private fun linePath(samples: LongArray, x: (Int) -> Float, y: (Long) -> Float) = Path().apply {
    samples.forEachIndexed { index, value ->
        val at = Offset(x(samples.size - 1 - index), y(value))
        if (index == 0) moveTo(at.x, at.y) else lineTo(at.x, at.y)
    }
}

private fun areaPath(line: Path, count: Int, x: (Int) -> Float, bottom: Float) = Path().apply {
    if (count > 1) {
        addPath(line)
        lineTo(x(0), bottom)
        lineTo(x(count - 1), bottom)
        close()
    }
}

/** With a ring of the background, so that it stays visible on the line. */
private fun DrawScope.dot(at: Offset, color: Color, background: Color) {
    drawCircle(background, 6.dp.toPx(), at)
    drawCircle(color, 4.dp.toPx(), at)
}

/** A bar for each day. A tap selects one; screen readers step through them like through the values of a slider. */
@Composable
fun DayChart(
    days: List<Day>,
    selected: Int?,
    onSelect: (Int?) -> Unit,
    color: Color,
    background: Color,
    description: String,
    selectedDescription: String,
    dayLabel: (Day) -> String,
    modifier: Modifier = Modifier,
) {
    val measurer = rememberTextMeasurer()
    val direction = LocalLayoutDirection.current
    val style = MaterialTheme.typography.labelSmall
    val colors = chartColors(background)
    val select by rememberUpdatedState(onSelect)
    val current by rememberUpdatedState(selected)
    // Where the bars were drawn last, for the finger to find them.
    val drawn = remember { floatArrayOf(0f, 1f) }
    Spacer(
        modifier
            .fillMaxWidth()
            .height(172.dp * LocalDensity.current.fontScale.coerceIn(1f, 1.4f))
            .semantics {
                contentDescription = description
                stateDescription = selectedDescription
                progressBarRangeInfo = ProgressBarRangeInfo(
                    (selected ?: days.lastIndex).toFloat(),
                    0f..days.lastIndex.toFloat().coerceAtLeast(0f),
                    (days.size - 2).coerceAtLeast(0),
                )
                setProgress { value ->
                    select(value.roundToInt().coerceIn(days.indices))
                    true
                }
            }
            .pointerInput(days.size, direction) {
                detectTapGestures { at ->
                    val index = ((plotted(at, direction).x - drawn[0]) / drawn[1]).toInt()
                    select(index.takeIf { it in days.indices && it != current })
                }
            }
            .drawWithCache {
                val top = ChartData.roundTop((days.maxOfOrNull { it.downloaded } ?: 0).coerceAtLeast(1000))
                val texts = days.map { measurer.measure(dayLabel(it), style, maxLines = 1) }
                val sample = texts.maxBy { it.size.width }
                val axis = Axis(this, measurer, style, top, "", below = sample.size.height + 4.dp.toPx())
                val plot = axis.plot
                val slot = (size.width - plot.left) / days.size.coerceAtLeast(1)
                drawn[0] = plot.left
                drawn[1] = slot
                val width = (slot - 2.dp.toPx()).coerceIn(1f, 24.dp.toPx())
                val radius = CornerRadius(minOf(4.dp.toPx(), width / 2))
                val bars = days.mapIndexed { index, day ->
                    val left = plot.left + slot * index + (slot - width) / 2
                    // However little, it is more than nothing.
                    val tall = (plot.height * (day.downloaded.toDouble() / top)).toFloat().coerceAtLeast(2.dp.toPx())
                    val rect = Rect(left, plot.bottom - tall, left + width, plot.bottom)
                    if (day.downloaded == 0L) null else Path().apply {
                        addRoundRect(RoundRect(rect, topLeft = radius, topRight = radius))
                    }
                }
                val step = ChartData.labelStep(slot, sample.size.width + 12.dp.toPx())
                val labels = days.indices.filter { (days.lastIndex - it) % step == 0 }
                    .map { it to texts[it] }
                onDrawBehind {
                    axis.draw(this, colors)
                    plotted {
                        bars.forEachIndexed { index, bar ->
                            if (bar != null) drawPath(bar, color, alpha = if (selected == null || selected == index) 1f else 0.4f)
                        }
                    }
                    for ((index, text) in labels) {
                        val center = plot.left + slot * (index + 0.5f)
                        val x = (center - text.size.width / 2).coerceIn(0f, size.width - text.size.width)
                        label(text, colors.text, Offset(x, size.height - text.size.height))
                    }
                }
            },
    )
}

/** Something must look different from nothing. */
private fun ChartColors.shade(color: Color, percent: Int) =
    if (percent <= 0) ground else lerp(ground, color, 0.2f + 0.8f * percent.coerceAtMost(100) / 100)

private fun DrawScope.frame(at: Offset, side: Float, color: Color) {
    val width = 2.dp.toPx()
    val around = Offset(at.x - width / 2, at.y - width / 2)
    drawRoundRect(color, around, Size(side + width, side + width), CornerRadius(3.dp.toPx()), Stroke(width))
}

/**
 * The file from its beginning at the top left to its end: the fuller a cell, the more of its stretch is there.
 * A frame marks each cell in which a connection works. [onTouch] gets the cell under the finger, or null.
 */
@Composable
fun PartsMap(
    map: ByteArray,
    connections: List<Int>,
    color: Color,
    background: Color,
    description: String,
    touched: Int?,
    onTouch: (Int?) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = chartColors(background)
    val marker = MaterialTheme.colorScheme.onSurface
    val touch by rememberUpdatedState(onTouch)
    val direction = LocalLayoutDirection.current
    BoxWithConstraints(modifier.fillMaxWidth().semantics { contentDescription = description }) {
        // The map has 256 cells, so that a power of two makes full rows.
        val columns = generateSequence(16) { it * 2 }.takeWhile { maxWidth / it >= 9.dp && it <= map.size }.lastOrNull() ?: 16
        val slot = maxWidth / columns
        val cells by rememberUpdatedState(map.size)
        Spacer(
            Modifier.fillMaxWidth().height(slot * ChartData.rowsOf(map.size, columns))
                .pointerInput(columns, direction) {
                    val pitch = size.width / columns.toFloat()
                    trackFinger(direction) { at ->
                        val cell = at?.let {
                            val column = (it.x / pitch).toInt().coerceIn(0, columns - 1)
                            (it.y / pitch).toInt().coerceAtLeast(0) * columns + column
                        }
                        touch(cell?.coerceAtMost(cells - 1))
                    }
                }
                .drawWithCache {
                    val pitch = size.width / columns
                    val side = pitch - 2.dp.toPx().coerceAtMost(pitch / 4)
                    val cell = Size(side, side)
                    val radius = CornerRadius(2.dp.toPx())
                    fun place(index: Int) = Offset(index % columns * pitch, index / columns * pitch)
                    onDrawBehind {
                        plotted {
                            map.forEachIndexed { index, percent ->
                                drawRoundRect(colors.shade(color, percent.toInt()), place(index), cell, radius)
                            }
                            for (index in connections) frame(place(index), side, marker)
                            touched?.let { frame(place(it), side, colors.text) }
                        }
                    }
                },
        )
    }
}

/** What the cells of a [PartsMap] mean. */
@Composable
fun PartsLegend(color: Color, connected: Boolean) {
    val colors = chartColors(cardColor)
    val marker = MaterialTheme.colorScheme.onSurface
    FlowRow(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        for ((label, percent) in listOf(R.string.parts_there to 100, R.string.parts_partly to 40, R.string.parts_missing to 0)) {
            LegendEntry(stringResource(label)) { drawRoundRect(colors.shade(color, percent), cornerRadius = CornerRadius(2.dp.toPx())) }
        }
        if (connected) LegendEntry(stringResource(R.string.parts_connection)) { frame(Offset.Zero, size.width, marker) }
    }
}

@Composable
private fun LegendEntry(label: String, draw: DrawScope.() -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Spacer(Modifier.size(10.dp).drawBehind(draw))
        Text(label, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** How much of a whole, as a flat bar without any end mark. */
@Composable
fun ShareBar(fraction: Float, color: Color, modifier: Modifier = Modifier, height: Dp = 6.dp) {
    val ground = ground
    Spacer(
        modifier.fillMaxWidth().height(height).drawWithCache {
            val radius = CornerRadius(size.height / 2)
            val filled = size.width * fraction.coerceIn(0f, 1f)
            val visible = if (filled > 0) filled.coerceAtLeast(size.height) else 0f
            onDrawBehind {
                drawRoundRect(ground, cornerRadius = radius)
                val left = if (layoutDirection == LayoutDirection.Rtl) size.width - visible else 0f
                if (color.isSpecified) drawRoundRect(color, Offset(left, 0f), Size(visible, size.height), radius)
            }
        },
    )
}
