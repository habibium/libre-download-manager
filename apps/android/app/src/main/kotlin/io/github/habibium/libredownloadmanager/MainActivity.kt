package io.github.habibium.libredownloadmanager

import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.habibium.libredownloadmanager.ui.AppTheme
import io.github.habibium.libredownloadmanager.ui.HomeScreen

class MainActivity : ComponentActivity() {
    private var requested by mutableStateOf<ULong?>(null)
    private var notificationsOn by mutableStateOf(true)

    override fun attachBaseContext(newBase: Context) {
        super.attachBaseContext(newBase)
        Language.apply(this, newBase)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) requested = idIn(intent)
        val app = App.of(this)
        app.downloads.open()
        setContent {
            AppTheme { HomeScreen(app, requested, onRequestDone = { requested = null }, notificationsOn) }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        idIn(intent)?.let { requested = it }
    }

    override fun onResume() {
        super.onResume()
        // May have changed in the system's settings.
        notificationsOn = getSystemService(NotificationManager::class.java).areNotificationsEnabled()
    }

    override fun onStop() {
        super.onStop()
        // Nobody sees the offer to undo it any more.
        App.of(this).downloads.finishRemoval()
    }

    /** Any app can send one. An unknown ID shows nothing, and a known one only what is in the list anyway. */
    private fun idIn(intent: Intent): ULong? =
        if (intent.action == SHOW) intent.getLongExtra(ID, 0).takeIf { it > 0 }?.toULong() else null

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        // The colour of the system's icons follows the theme.
        enableEdgeToEdge()
    }

    companion object {
        const val SHOW = "show"
        const val ID = "id"
    }
}
