package io.github.habibium.libredownloadmanager

import android.app.NotificationManager
import android.content.res.Configuration
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.habibium.libredownloadmanager.ui.AppTheme
import io.github.habibium.libredownloadmanager.ui.SettingsScreen

class SettingsActivity : ComponentActivity() {
    private var notificationsOn by mutableStateOf(true)

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val app = App.of(this)
        app.downloads.open()
        setContent { AppTheme { SettingsScreen(app, notificationsOn, onBack = ::finish) } }
    }

    override fun onResume() {
        super.onResume()
        // May have changed in the system's settings.
        notificationsOn = getSystemService(NotificationManager::class.java).areNotificationsEnabled()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        enableEdgeToEdge()
    }
}
