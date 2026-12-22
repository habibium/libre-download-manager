package io.github.habibium.libredownloadmanager

import android.content.Intent
import android.content.res.Configuration
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import io.github.habibium.libredownloadmanager.ui.AppTheme
import io.github.habibium.libredownloadmanager.ui.MainScreen

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val app = App.of(this)
        app.downloads.open()
        setContent {
            AppTheme {
                MainScreen(app, onSettings = { startActivity(Intent(this, SettingsActivity::class.java)) })
            }
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        // The colour of the system's icons follows the theme.
        enableEdgeToEdge()
    }
}
