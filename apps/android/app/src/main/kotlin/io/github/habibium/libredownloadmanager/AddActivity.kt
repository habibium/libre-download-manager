package io.github.habibium.libredownloadmanager

import android.content.Intent
import android.content.res.Configuration
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.lifecycleScope
import io.github.habibium.libredownloadmanager.ui.AddSheet
import io.github.habibium.libredownloadmanager.ui.AppTheme
import kotlinx.coroutines.launch

/**
 * Offers links from other apps for download, on top of their own window. Any app can start this, so it only
 * fills in the form and leaves everything else to the user.
 */
class AddActivity : ComponentActivity() {
    private var links by mutableStateOf(emptyList<String>())

    /** Whether the user went elsewhere without an answer to the last offer. */
    private var abandoned = false

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        links = savedInstanceState?.getStringArrayList(LINKS) ?: linksIn(intent)
        if (links.isEmpty()) {
            Toast.makeText(this, R.string.no_link_shared, Toast.LENGTH_LONG).show()
            finish()
            return
        }
        val app = App.of(this)
        app.downloads.open()
        setContent {
            AppTheme {
                key(links) {
                    AddSheet(app, links, onAdded = { count, _ -> added(app, count) }, onDismiss = ::finish)
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        val new = linksIn(intent)
        if (new.isEmpty()) return
        links = if (abandoned) new else (links + new).distinct()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putStringArrayList(LINKS, ArrayList(links))
    }

    override fun onResume() {
        super.onResume()
        abandoned = false
    }

    override fun onStop() {
        super.onStop()
        abandoned = true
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
        const val LINKS = "links"
    }
}
