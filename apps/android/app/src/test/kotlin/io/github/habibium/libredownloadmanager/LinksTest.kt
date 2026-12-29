package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.Link
import io.github.habibium.libredownloadmanager.engine.LinkKind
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
            "ftp://example.com/a",
            "FTPS://example.com/a",
            "http://[::1]:80/",
            "magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a&dn=a",
            "MAGNET:?dn=x&xt=urn:btmh:1220abcd",
        )) {
            assertTrue(link, Links.isLink(link))
        }
        for (other in listOf(
            "",
            "example.com/a",
            "ftp://",
            "sftp://example.com/a",
            "https://",
            "https:///a",
            "https://a b",
            "https://?a",
            "file:///etc",
            "javascript:alert(1)",
            "content://media/1",
            "intent://a.test/#Intent;scheme=https;end",
            "https://a.test/\u0000",
            "magnet:",
            "magnet:?dn=only-a-name",
            "magnet:?xt=urn:btih:abc def",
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
    fun knowsWhatLeadsToATorrent() {
        assertTrue(Links.isTorrent("magnet:?xt=urn:btih:abc"))
        assertTrue(Links.isTorrent("https://a.test/x.TORRENT?key=1#a"))
        assertFalse(Links.isTorrent("https://a.test/x.iso?file=y.torrent"))
        assertEquals("Alpine Images 3.23", Links.torrentName("magnet:?xt=urn:btih:abc&dn=Alpine+Images%203.23&tr=x"))
        assertEquals("a+b c", Links.torrentName("https://a.test/a+b%20c.torrent"))
        assertNull(Links.torrentName("magnet:?xt=urn:btih:abc"))
        assertEquals("100%", Links.torrentName("magnet:?dn=100%&xt=urn:btih:abc"))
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
    fun aLinkHasTheBestNameThereIs() {
        assertEquals("a.zip", Link("https://a.test/a.zip?x", LinkKind.FILE, "a.zip", null, "Download").title)
        assertEquals("Contact", Link("https://a.test/contact", LinkKind.PAGE, null, null, "Contact").title)
        assertEquals("Free Film", Links.guess("magnet:?xt=urn:btih:abc&dn=Free+Film").title)
        assertEquals("https://a.test/", Links.guess("https://a.test/").title)
    }

    @Test
    fun passwordsAreNotShown() {
        for ((link, shown) in listOf(
            "ftp://anna:p@ss@files.test:21/a.zip" to "ftp://anna:•••@files.test:21/a.zip",
            "https://anna@files.test/a" to "https://anna@files.test/a",
            "https://anna:@files.test/a" to "https://anna:@files.test/a",
            "https://files.test:80/a:b@c" to "https://files.test:80/a:b@c",
            "magnet:?xt=urn:btih:abc" to "magnet:?xt=urn:btih:abc",
        )) assertEquals(shown, Links.withoutPassword(link))
        assertEquals("https://anna:•••@files.test/", Links.guess("https://anna:secret@files.test/").title)
    }

    @Test
    fun linesKeepWhatWasTyped() {
        assertEquals(listOf("ftp://a.test/1", "hello world"), Links.lines(" ftp://a.test/1\n\nhello world \nftp://a.test/1"))
    }
}
