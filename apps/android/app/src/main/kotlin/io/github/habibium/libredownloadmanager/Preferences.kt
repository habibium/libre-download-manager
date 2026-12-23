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
        const val ASKED = "asked_for_notifications"
    }
}
