package io.github.habibium.libredownloadmanager

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.compose.foundation.background
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Starts planned downloads, and continues others after a restart of the device or an update. Alarms are forgotten then;
 * jobs are not.
 */
class RestartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = App.of(context)
        val restarted = intent.action == Intent.ACTION_BOOT_COMPLETED || intent.action == Intent.ACTION_MY_PACKAGE_REPLACED
        if (restarted && context.resources.getBoolean(R.bool.uses_service) && app.preferences.hasUnfinished) {
            TransferService.start(context)
        }
        val planned = app.preferences.nextStart
        if (planned == 0L) return
        val isDue = planned * 1000 <= System.currentTimeMillis()
        // The hours for downloads follow the clock on the wall.
        val clockChanged = intent.action == Intent.ACTION_TIME_CHANGED || intent.action == Intent.ACTION_TIMEZONE_CHANGED
        if (!isDue && !clockChanged) return WakeUp.set(context, planned)
        val pending = goAsync()
        app.scope.launch {
            try {
                withTimeoutOrNull(8.seconds) { app.background.wakeUp() }
            } finally {
                pending.finish()
            }
        }
    }

    companion object {
        const val WAKE_UP = "wake_up"
    }
}
