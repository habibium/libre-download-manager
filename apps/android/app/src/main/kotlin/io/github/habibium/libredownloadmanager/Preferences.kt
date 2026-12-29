package io.github.habibium.libredownloadmanager

import android.content.Context
import androidx.core.content.edit
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** What the engine knows nothing about. */
class Preferences(context: Context) {
    private val saved = context.getSharedPreferences("app", Context.MODE_PRIVATE)
    private val mutableUnmeteredOnly = MutableStateFlow(saved.getBoolean(UNMETERED_ONLY, false))

    val unmeteredOnly: StateFlow<Boolean> = mutableUnmeteredOnly

    fun setUnmeteredOnly(value: Boolean) {
        mutableUnmeteredOnly.value = value
        saved.edit { putBoolean(UNMETERED_ONLY, value) }
    }

    private val mutableOffersClipboard = MutableStateFlow(saved.getBoolean(OFFERS_CLIPBOARD, true))

    val offersClipboard: StateFlow<Boolean> = mutableOffersClipboard

    fun setOffersClipboard(value: Boolean) {
        mutableOffersClipboard.value = value
        saved.edit { putBoolean(OFFERS_CLIPBOARD, value) }
    }

    /** When the clipboard was filled that was last offered, and the one that was last read. */
    var offeredClip: Long
        get() = saved.getLong(OFFERED_CLIP, 0)
        set(value) = saved.edit { putLong(OFFERED_CLIP, value) }
    var readClip: Long
        get() = saved.getLong(READ_CLIP, 0)
        set(value) = saved.edit { putLong(READ_CLIP, value) }

    /** When the next planned download starts, in Unix seconds, for the time after a restart. 0 for never. */
    var nextStart: Long
        get() = saved.getLong(NEXT_START, 0)
        set(value) {
            if (value != nextStart) saved.edit { putLong(NEXT_START, value) }
        }

    /** Whether downloads were running, for the time after a restart of the device. */
    var hasUnfinished: Boolean
        get() = saved.getBoolean(UNFINISHED, false)
        set(value) {
            if (value != hasUnfinished) saved.edit { putBoolean(UNFINISHED, value) }
        }

    /** The system does not tell whether it would still show its question. */
    var askedForNotifications: Boolean
        get() = saved.getBoolean(ASKED, false)
        set(value) = saved.edit { putBoolean(ASKED, value) }

    private companion object {
        const val UNMETERED_ONLY = "unmetered_only"
        const val UNFINISHED = "unfinished"
        const val OFFERS_CLIPBOARD = "offers_clipboard"
        const val OFFERED_CLIP = "offered_clip"
        const val READ_CLIP = "read_clip"
        const val NEXT_START = "next_start"
        const val ASKED = "asked_for_notifications"
    }
}
