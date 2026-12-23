package io.github.habibium.libredownloadmanager.ui

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.CacheDrawScope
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
import androidx.compose.ui.graphics.isSpecified
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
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
import kotlin.math.roundToInt

// All charts of the app. They redraw when a new sample arrives, once a second at most, and never in between.
// Time runs to the right in every language.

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

/**
 * For what is sent. The theme's own third colour is often as bright as its first one, which is that of
 * downloads, and some people could not tell them apart.
 */
val uploadColor: Color
    @Composable get() = MaterialTheme.colorScheme.run {
        if (surface.luminance() > 0.5f) lerp(tertiary, onSurface, 0.4f) else lerp(tertiary, surface, 0.35f)
    }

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
    private val inside: Boolean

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
        for (y in labels.map { it.y } + plot.bottom) {
            drawLine(colors.grid, Offset(plot.left, y), Offset(size.width, y), 1.dp.toPx())
        }
        for (label in labels) {
            val y = if (inside) label.y - label.text.size.height else label.y - label.text.size.height / 2
            drawText(label.text, colors.text, Offset(0f, y))
        }
    }
}

/**
 * Speed over time. [samples] has one value per second, the latest last. [onScrub] gets the age in seconds of
 * the sample under the finger, or null when it is lifted.
 */
@Composable
fun SpeedChart(
    samples: LongArray,
    color: Color,
    background: Color,
    description: String,
    startLabel: (seconds: Int) -> String,
    nowLabel: String,
    modifier: Modifier = Modifier,
    limit: Long = 0,
    limitLabel: String = "",
    scrubbedAge: Int? = null,
    onScrub: (Int?) -> Unit = {},
    height: Dp = 148.dp,
) {
    val measurer = rememberTextMeasurer()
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
            .pointerInput(Unit) {
                fun ageAt(x: Float): Int? {
                    val age = ((drawn[1] - x) / (drawn[1] - drawn[0]) * (seconds - 1)).roundToInt()
                    return if (count == 0) null else age.coerceIn(0, count - 1)
                }
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    scrub(ageAt(down.position.x))
                    val drag = awaitHorizontalTouchSlopOrCancellation(down.id) { change, _ -> change.consume() }
                    if (drag != null) {
                        horizontalDrag(drag.id) { change ->
                            scrub(ageAt(change.position.x))
                            change.consume()
                        }
                    }
                    scrub(null)
                }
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
                    drawPath(area, color, alpha = 0.16f)
                    if (ChartData.showsLimit(peak, limit)) {
                        val y = y(limit)
                        drawLine(colors.text, Offset(plot.left, y), Offset(size.width, y), 1.5.dp.toPx(), pathEffect = dashes)
                        val above = y - limitText.size.height - 2.dp.toPx()
                        val place = if (above >= 0) above else y + 2.dp.toPx()
                        drawText(limitText, colors.text, Offset(size.width - limitText.size.width, place))
                    }
                    drawPath(line, color, style = Stroke(2.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
                    val age = scrubbedAge?.coerceAtMost(samples.size - 1)
                    if (age != null && age >= 0) {
                        drawLine(colors.text, Offset(x(age), plot.top), Offset(x(age), plot.bottom), 1.dp.toPx())
                    }
                    if (samples.isNotEmpty()) {
                        val marked = age?.coerceAtLeast(0) ?: 0
                        dot(Offset(x(marked), y(samples[samples.size - 1 - marked])), color, colors.background)
                    }
                    drawText(start, colors.text, Offset(plot.left, size.height - start.size.height))
                    drawText(now, colors.text, Offset(size.width - now.size.width, size.height - now.size.height))
                }
            },
    )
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
                drawPath(area, color, alpha = 0.16f)
                drawPath(line, color, style = Stroke(2.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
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
    modifier: Modifier = Modifier,
) {
    val measurer = rememberTextMeasurer()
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
            .pointerInput(days.size) {
                detectTapGestures { at ->
                    val index = ((at.x - drawn[0]) / drawn[1]).toInt()
                    select(index.takeIf { it in days.indices && it != current })
                }
            }
            .drawWithCache {
                val top = ChartData.roundTop((days.maxOfOrNull { it.downloaded } ?: 0).coerceAtLeast(1000))
                val sample = measurer.measure("30", style)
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
                val step = ChartData.labelStep(slot, sample.size.width + 8.dp.toPx())
                val labels = days.indices.filter { (days.lastIndex - it) % step == 0 }
                    .map { it to measurer.measure(days[it].date.dayOfMonth.toString(), style) }
                onDrawBehind {
                    axis.draw(this, colors)
                    bars.forEachIndexed { index, bar ->
                        if (bar != null) drawPath(bar, color, alpha = if (selected == null || selected == index) 1f else 0.4f)
                    }
                    for ((index, label) in labels) {
                        val center = plot.left + slot * (index + 0.5f)
                        val x = (center - label.size.width / 2).coerceIn(0f, size.width - label.size.width)
                        drawText(label, colors.text, Offset(x, size.height - label.size.height))
                    }
                }
            },
    )
}

/**
 * The file from its beginning at the top left to its end: the fuller a cell, the more of its stretch is there.
 * A dot marks each cell in which a connection works.
 */
@Composable
fun PartsMap(map: ByteArray, connections: List<Int>, color: Color, background: Color, description: String, modifier: Modifier = Modifier) {
    val colors = chartColors(background)
    val marker = MaterialTheme.colorScheme.onSurface
    BoxWithConstraints(modifier.fillMaxWidth().semantics { contentDescription = description }) {
        // The map has 256 cells, so that a power of two makes full rows.
        val columns = generateSequence(16) { it * 2 }.takeWhile { maxWidth / it >= 8.dp && it <= map.size }.lastOrNull() ?: 16
        val slot = maxWidth / columns
        Spacer(
            Modifier.fillMaxWidth().height(slot * ChartData.rowsOf(map.size, columns)).drawWithCache {
                val pitch = size.width / columns
                val gap = 2.dp.toPx().coerceAtMost(pitch / 4)
                val cell = Size(pitch - gap, pitch - gap)
                val radius = CornerRadius(2.dp.toPx())
                fun place(index: Int) = Offset(index % columns * pitch, index / columns * pitch)
                onDrawBehind {
                    map.forEachIndexed { index, percent ->
                        val filled = percent.toInt().coerceIn(0, 100)
                        // Something must look different from nothing.
                        val amount = if (filled == 0) 0f else 0.2f + 0.8f * filled / 100
                        drawRoundRect(lerp(colors.ground, color, amount), place(index), cell, radius)
                    }
                    for (index in connections) {
                        val center = place(index) + Offset(cell.width / 2, cell.height / 2)
                        drawCircle(colors.background, pitch * 0.48f, center)
                        drawCircle(marker, pitch * 0.28f, center)
                    }
                }
            },
        )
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
