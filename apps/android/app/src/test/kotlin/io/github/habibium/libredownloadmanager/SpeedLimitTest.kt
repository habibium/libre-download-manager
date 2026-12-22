package io.github.habibium.libredownloadmanager

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SpeedLimitTest {
    @Test
    fun acceptsPointAndComma() {
        assertEquals(2_500_000uL, SpeedLimit.parse("2.5"))
        assertEquals(2_500_000uL, SpeedLimit.parse(" 2,5 "))
        assertEquals(1_000_000uL, SpeedLimit.parse("1"))
        assertEquals(500_000uL, SpeedLimit.parse(".5"))
    }

    @Test
    fun refusesNonsenseAndCapsExtremes() {
        for (text in listOf("", ".", "0", "0.0", "fast", "-1", "1.2.3", "1e9", "1 000")) assertNull(text, SpeedLimit.parse(text))
        assertEquals(1_000uL, SpeedLimit.parse("0.000001"))
        assertEquals(10_000_000_000uL, SpeedLimit.parse("999999"))
    }

    @Test
    fun whatIsShownParsesBack() {
        for (speed in listOf(1_000uL, 123_000uL, 1_000_000uL, 2_500_000_000uL)) {
            assertEquals(speed, SpeedLimit.parse(SpeedLimit.format(speed)))
        }
        assertEquals("2.5", SpeedLimit.format(2_500_000uL))
        assertEquals("100", SpeedLimit.format(100_000_000uL))
    }
}
