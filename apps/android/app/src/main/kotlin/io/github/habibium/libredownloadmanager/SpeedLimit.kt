package io.github.habibium.libredownloadmanager

import java.math.BigDecimal
import java.math.RoundingMode

/** Speed limits are entered in MB/s, with a point or a comma. */
object SpeedLimit {
    const val DEFAULT: ULong = 1_000_000uL
    private val megabyte = BigDecimal(1_000_000)
    private val lowest = BigDecimal(1_000)
    private val highest = BigDecimal("10000000000")

    /** Bytes per second, or null for anything that is not a speed. */
    fun parse(text: String): ULong? {
        val value = text.trim().replace(',', '.').takeIf { Regex("[0-9]{0,6}(\\.[0-9]{0,6})?").matches(it) }
        val bytes = value?.toBigDecimalOrNull()?.multiply(megabyte) ?: return null
        if (bytes.signum() == 0) return null
        return bytes.coerceIn(lowest, highest).toLong().toULong()
    }

    fun format(bytesPerSecond: ULong): String {
        val value = BigDecimal(bytesPerSecond.toLong()).divide(megabyte, 3, RoundingMode.HALF_UP)
        return if (value.signum() == 0) "0" else value.stripTrailingZeros().toPlainString()
    }
}
