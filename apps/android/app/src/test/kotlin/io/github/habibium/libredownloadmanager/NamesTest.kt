package io.github.habibium.libredownloadmanager

import java.net.InetAddress
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NamesTest {
    @Test
    fun subfoldersAreTidied() {
        assertEquals("", Folders.checkSubfolder("  "))
        assertEquals("Films/2026", Folders.checkSubfolder("/Films/ 2026 /"))
        assertEquals("ছবি", Folders.checkSubfolder("ছবি"))
    }

    @Test
    fun subfoldersStayInsideAndValid() {
        for (text in listOf("..", "a/../b", ".hidden", "a:b", "what?", "a\\b", "a.", "a\nb", "x".repeat(201))) {
            assertNull(text, Folders.checkSubfolder(text))
        }
    }

    @Test
    fun recognisesServersAtHome() {
        for (address in listOf("192.168.1.5", "10.0.2.2", "172.16.0.1", "169.254.1.1", "100.64.0.1", "fd00::1", "fe80::1")) {
            assertTrue(address, LocalNetwork.isLocal(InetAddress.getByName(address)))
        }
        for (address in listOf("127.0.0.1", "::1", "93.184.216.34", "172.32.0.1", "100.128.0.1", "2606:4700::1111")) {
            assertFalse(address, LocalNetwork.isLocal(InetAddress.getByName(address)))
        }
        assertTrue(LocalNetwork.isLocalName("nas.local"))
        assertFalse(LocalNetwork.isLocalName("local.example.com"))
    }
}
