package io.github.habibium.libredownloadmanager

import android.content.Intent
import android.content.res.Configuration
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.lifecycle.lifecycleScope
import io.github.habibium.libredownloadmanager.ui.AddSheet
import io.github.habibium.libredownloadmanager.ui.AppTheme
import kotlinx.coroutines.launch

/**
 * Offers links from other apps for download, on top of their own window. Any app can start this, so it only
 * fills in the form and leaves everything else to the user.
 */
class AddActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val links = linksIn(intent)
        if (links.isEmpty()) {
            Toast.makeText(this, R.string.no_link_shared, Toast.LENGTH_LONG).show()
            finish()
            return
        }
        val app = App.of(this)
        app.downloads.open()
        setContent {
            AppTheme { AddSheet(app, links, onAdded = { count, _ -> added(app, count) }, onDismiss = ::finish) }
        }
    }

    private fun added(app: App, count: Int) {
        Toast.makeText(this, resources.getQuantityString(R.plurals.added, count, count), Toast.LENGTH_SHORT).show()
        lifecycleScope.launch {
            // Once this window is gone, the system may refuse to let the downloads run.
            app.background.settle()
            finish()
        }
    }

    private fun linksIn(intent: Intent): List<String> = when (intent.action) {
        Intent.ACTION_SEND -> Links.find(intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString().orEmpty())
        Intent.ACTION_VIEW -> listOfNotNull(intent.dataString?.takeIf(Links::isLink))
        else -> emptyList()
    }.take(MAX_LINKS)

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        enableEdgeToEdge()
    }

    private companion object {
        const val MAX_LINKS = 200
    }
}
