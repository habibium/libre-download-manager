package io.github.habibium.libredownloadmanager

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.Proxy
import android.net.ProxyInfo
import androidx.core.content.ContextCompat
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

enum class Connection { None, Metered, Unmetered }

data class SystemProxy(val address: String, val bypass: List<String>)

/** Watches the network that the engine's connections use. */
class NetworkMonitor(context: Context) {
    private val manager = context.getSystemService(ConnectivityManager::class.java)
    private val mutableConnection = MutableStateFlow(
        connectionOf(manager.activeNetwork?.let(manager::getNetworkCapabilities), blocked = false),
    )

    val connection: StateFlow<Connection> = mutableConnection
    private val mutableProxy = MutableStateFlow(proxyOf(manager.defaultProxy))

    /** Of the network, which native code cannot see. */
    val proxy: StateFlow<SystemProxy?> = mutableProxy

    init {
        manager.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            private var capabilities: NetworkCapabilities? = null
            private var blocked = false

            override fun onCapabilitiesChanged(network: Network, networkCapabilities: NetworkCapabilities) {
                capabilities = networkCapabilities
                update()
            }

            override fun onBlockedStatusChanged(network: Network, blocked: Boolean) {
                this.blocked = blocked
                update()
            }

            override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) = updateProxy()

            override fun onLost(network: Network) {
                capabilities = null
                update()
            }

            private fun update() {
                mutableConnection.value = connectionOf(capabilities, blocked)
            }
        })
        // One that holds for all networks belongs to none of them.
        val changes = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = updateProxy()
        }
        ContextCompat.registerReceiver(context, changes, IntentFilter(Proxy.PROXY_CHANGE_ACTION), ContextCompat.RECEIVER_EXPORTED)
    }

    private fun updateProxy() {
        mutableProxy.value = proxyOf(manager.defaultProxy)
    }

    private fun proxyOf(info: ProxyInfo?): SystemProxy? {
        val host = info?.host?.ifEmpty { null } ?: return null
        // With a script, Android runs a proxy of its own, whose port is only here.
        val port = info.port.takeIf { it > 0 } ?: System.getProperty("http.proxyPort")?.toIntOrNull() ?: return null
        return SystemProxy("http://${if (':' in host) "[$host]" else host}:$port", info.exclusionList.filter(String::isNotEmpty))
    }

    private fun connectionOf(capabilities: NetworkCapabilities?, blocked: Boolean) = when {
        capabilities == null || blocked -> Connection.None
        capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) -> Connection.Unmetered
        capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_TEMPORARILY_NOT_METERED) -> Connection.Unmetered
        else -> Connection.Metered
    }
}
