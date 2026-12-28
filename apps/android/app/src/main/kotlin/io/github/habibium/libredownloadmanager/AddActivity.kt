package io.github.habibium.libredownloadmanager

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.net.Uri
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.IntentCompat
import androidx.lifecycle.lifecycleScope
import io.github.habibium.libredownloadmanager.ui.AddSheet
import io.github.habibium.libredownloadmanager.ui.AppTheme
import java.io.IOException
import kotlinx.coroutines.launch

/**
 * Offers links and torrent files from other apps for download, on top of their own window. Any app can start this, so it only
 * fills in the form and leaves everything else to the user.
 */
class AddActivity : ComponentActivity() {
    private var offer by mutableStateOf(Offer())

    /** Whether the user went elsewhere without an answer to the last offer. */
    private var abandoned = false

    override fun attachBaseContext(newBase: Context) {
        super.attachBaseContext(newBase)
        Language.apply(this, newBase)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val app = App.of(this)
        app.downloads.open()
        setContent {
            AppTheme {
                if (!offer.isEmpty) {
                    key(offer) { AddSheet(app, offer, onDone = { count, _ -> added(app, count) }, onDismiss = ::finish) }
                }
            }
        }
        val saved = savedInstanceState?.getStringArrayList(LINKS)
        if (saved.isNullOrEmpty()) receive(intent) else offer = Offer(saved, look = lookFor(intent))
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receive(intent)
    }

    private fun receive(intent: Intent) {
        val file = torrentIn(intent)
        if (file == null) return take(Offer(linksIn(intent), look = lookFor(intent)))
        lifecycleScope.launch {
            // The right to read it ends with this activity.
            take(
                try {
                    Offer(torrents = listOf(TorrentFiles.read(this@AddActivity, file)))
                } catch (_: IOException) {
                    Offer()
                },
                otherwise = R.string.no_torrent,
            )
        }
    }

    private fun take(new: Offer, @StringRes otherwise: Int = R.string.no_link_shared) {
        if (!new.isEmpty) {
            // Until the engine is open, nobody could have answered the last one.
            val hadAnswer = App.of(this).downloads.settings.value != null
            offer = if (abandoned && hadAnswer) new else offer + new
        } else if (offer.isEmpty) {
            Toast.makeText(this, otherwise, Toast.LENGTH_LONG).show()
            finish()
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putStringArrayList(LINKS, ArrayList(offer.links))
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
        val message = if (count == 0) getString(R.string.nothing_added) else resources.getQuantityString(R.plurals.added, count, count)
        Toast.makeText(this, message, Toast.LENGTH_SHORT).show()
        lifecycleScope.launch {
            // Once this window is gone, the system may refuse to let the downloads run.
            app.background.settle()
            finish()
        }
    }

    /** Whoever shares a page wants what is on it. */
    private fun lookFor(intent: Intent) = if (intent.action == Intent.ACTION_SEND) Look.OnPages else Look.Nowhere

    private fun linksIn(intent: Intent): List<String> = when (intent.action) {
        Intent.ACTION_SEND -> Links.find(intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString().orEmpty())
        Intent.ACTION_VIEW -> listOfNotNull(intent.dataString?.takeIf(Links::isLink))
        else -> emptyList()
    }.take(MAX_LINKS)

    private fun torrentIn(intent: Intent): Uri? = when (intent.action) {
        Intent.ACTION_SEND -> IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
        Intent.ACTION_VIEW -> intent.data?.takeIf { it.scheme == ContentResolver.SCHEME_CONTENT }
        else -> null
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        enableEdgeToEdge()
    }

    private companion object {
        const val MAX_LINKS = 200
        const val LINKS = "links"
    }
}
