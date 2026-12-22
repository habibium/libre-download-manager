package io.github.habibium.libredownloadmanager

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LinksTest {
    @Test
    fun acceptsOnlyWebLinks() {
        for (link in listOf(
            "https://example.com",
            "http://example.com/a.iso?x=1#f",
            "HTTPS://EXAMPLE.COM/a",
            "http://[::1]:80/",
        )) {
            assertTrue(link, Links.isLink(link))
        }
        for (other in listOf(
            "",
            "example.com/a",
            "ftp://example.com/a",
            "https://",
            "https:///a",
            "https://a b",
            "https://?a",
            "file:///etc",
            "javascript:alert(1)",
            "content://media/1",
            "intent://a.test/#Intent;scheme=https;end",
            "https://a.test/\u0000",
        )) {
            assertFalse(other, Links.isLink(other))
        }
    }

    @Test
    fun findsLinksInWhatAppsShare() {
        val shared = "A title with words\nhttps://a.test/1 and\r\nhttps://a.test/2 https://a.test/1"
        assertEquals(listOf("https://a.test/1", "https://a.test/2"), Links.find(shared))
        assertTrue(Links.find("nothing here").isEmpty())
    }

    @Test
    fun endlessTextIsCutOff() {
        assertTrue(Links.find("x ".repeat(200_000) + "https://a.test/1").isEmpty())
    }

    @Test
    fun proseIsNotAListOfLinks() {
        assertEquals(2, Links.only(" https://a.test/1 \n\nhttps://a.test/2\n")?.size)
        assertNull(Links.only("see https://a.test/1"))
        assertNull(Links.only("https://a.test/1\npassword"))
        assertNull(Links.only(" \n "))
    }

    @Test
    fun linesKeepWhatWasTyped() {
        assertEquals(listOf("ftp://a.test/1", "hello world"), Links.lines(" ftp://a.test/1\n\nhello world \nftp://a.test/1"))
    }
}
