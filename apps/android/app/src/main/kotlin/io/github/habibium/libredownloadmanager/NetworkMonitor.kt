package io.github.habibium.libredownloadmanager

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

enum class Connection { None, Metered, Unmetered }

/** Watches the network that the engine's connections use. */
class NetworkMonitor(context: Context) {
    private val manager = context.getSystemService(ConnectivityManager::class.java)
    private val mutableConnection = MutableStateFlow(
        connectionOf(manager.activeNetwork?.let(manager::getNetworkCapabilities), blocked = false),
    )

    val connection: StateFlow<Connection> = mutableConnection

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

            override fun onLost(network: Network) {
                capabilities = null
                update()
            }

            private fun update() {
                mutableConnection.value = connectionOf(capabilities, blocked)
            }
        })
    }

    private fun connectionOf(capabilities: NetworkCapabilities?, blocked: Boolean) = when {
        capabilities == null || blocked -> Connection.None
        capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) -> Connection.Unmetered
        capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_TEMPORARILY_NOT_METERED) -> Connection.Unmetered
        else -> Connection.Metered
    }
}
