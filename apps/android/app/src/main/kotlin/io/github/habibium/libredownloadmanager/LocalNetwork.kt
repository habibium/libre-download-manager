package io.github.habibium.libredownloadmanager

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.net.toUri
import java.net.Inet6Address
import java.net.InetAddress
import java.net.UnknownHostException
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runInterruptible
import kotlinx.coroutines.withTimeoutOrNull

/** From Android 17 on, servers at home can be reached only with a permission of their own. */
object LocalNetwork {
    @SuppressLint("InlinedApi") // Not asked for on older versions.
    const val PERMISSION = Manifest.permission.ACCESS_LOCAL_NETWORK

    /** Whether one of the [links] leads to a server that needs a permission the app does not have yet. */
    suspend fun needsPermission(context: Context, links: List<String>): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.CINNAMON_BUN) return false
        if (context.checkSelfPermission(PERMISSION) == PackageManager.PERMISSION_GRANTED) return false
        val hosts = links.mapNotNull { it.toUri().host }.distinct().take(MAX_HOSTS)
        if (hosts.any(::isLocalName)) return true
        return withTimeoutOrNull(3.seconds) { runInterruptible(Dispatchers.IO) { hosts.any(::resolvesToLocal) } } == true
    }

    /** Such names cannot even be looked up without the permission. */
    fun isLocalName(host: String): Boolean = host.endsWith(".local", ignoreCase = true)

    private fun resolvesToLocal(host: String): Boolean = try {
        InetAddress.getAllByName(host.removeSurrounding("[", "]")).any(::isLocal)
    } catch (_: UnknownHostException) {
        false
    }

    fun isLocal(address: InetAddress): Boolean {
        if (address.isLoopbackAddress) return false
        if (address.isSiteLocalAddress || address.isLinkLocalAddress) return true
        val bytes = address.address.map { it.toInt() and 0xff }
        return if (address is Inet6Address) bytes[0] and 0xfe == 0xfc else bytes[0] == 100 && bytes[1] in 64..127
    }

    private const val MAX_HOSTS = 10
}
