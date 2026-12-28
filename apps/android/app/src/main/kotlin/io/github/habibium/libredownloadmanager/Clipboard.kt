package io.github.habibium.libredownloadmanager

import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.view.textclassifier.TextClassifier
import androidx.compose.foundation.layout.only
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.delay

/** Android tells the user when an app reads the clipboard, so this happens once for each link, and only for links. */
object Clipboard {
    private fun manager(context: Context) = context.getSystemService(ClipboardManager::class.java)

    /** Every link in it. For when the user asks for it. */
    fun links(context: Context): List<String> {
        val clip = manager(context).primaryClip ?: return emptyList()
        val texts = (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).coerceToText(context) }
        return Links.find(texts.joinToString("\n"))
    }

    /** For an empty form. */
    fun suggestion(context: Context, preferences: Preferences): List<String>? {
        val description = manager(context).primaryClipDescription ?: return null
        if (description.timestamp == preferences.readClip || !looksLikeLink(description)) return null
        preferences.readClip = description.timestamp
        preferences.offeredClip = description.timestamp
        val item = manager(context).primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0) ?: return null
        return Links.only(item.coerceToText(context).toString())
    }

    /** Judges by what the system says about the text, without reading it. */
    fun looksLikeLink(description: ClipDescription): Boolean {
        if (!description.hasMimeType("text/*")) return false
        // Before, the system neither knows nor tells the user.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return true
        return description.classificationStatus == ClipDescription.CLASSIFICATION_COMPLETE &&
            description.getConfidenceScore(TextClassifier.TYPE_URL) >= 0.5f
    }

    /** Whether the system has judged the text, or never will. */
    fun isKnown(description: ClipDescription) = Build.VERSION.SDK_INT < Build.VERSION_CODES.S ||
        description.classificationStatus != ClipDescription.CLASSIFICATION_NOT_COMPLETE

    fun description(context: Context): ClipDescription? = manager(context).primaryClipDescription

    /** What this app has copied is no news. */
    fun ignore(context: Context, preferences: Preferences) {
        description(context)?.let { preferences.offeredClip = it.timestamp }
    }
}

/** Offers a link in the clipboard once, when the app comes to the front. */
@Stable
class ClipboardOffer(private val context: Context, private val preferences: Preferences) {
    var isThere by mutableStateOf(false)
        private set

    /** Needs the focus, without which Android hides the clipboard. */
    suspend fun look() {
        var description = Clipboard.description(context)
        // The system takes a moment to find out what it is.
        for (attempt in 1..10) {
            if (description == null || Clipboard.isKnown(description)) break
            delay(300.milliseconds)
            description = Clipboard.description(context)
        }
        if (description == null || !preferences.offersClipboard.value) return dismiss()
        if (description.timestamp == preferences.offeredClip) return
        preferences.offeredClip = description.timestamp
        isThere = Clipboard.looksLikeLink(description) &&
            (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S || Clipboard.links(context).isNotEmpty())
    }

    fun dismiss() {
        isThere = false
    }

    /** The links, which may turn out to be none. */
    fun take(): List<String> {
        dismiss()
        Clipboard.description(context)?.let { preferences.readClip = it.timestamp }
        return Clipboard.links(context)
    }
}
