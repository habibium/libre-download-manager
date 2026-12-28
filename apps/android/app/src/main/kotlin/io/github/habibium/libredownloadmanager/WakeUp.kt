package io.github.habibium.libredownloadmanager

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build

/**
 * Wakes the app when a planned download may start. Exact only if the user allows it; otherwise Android chooses a moment
 * soon after, also while the device sleeps.
 */
object WakeUp {
    private fun alarms(context: Context) = context.getSystemService(AlarmManager::class.java)

    fun mayBeExact(context: Context): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.S || alarms(context).canScheduleExactAlarms()

    /** Unix seconds, or null for never. Replaces the last one. */
    fun set(context: Context, at: Long?) {
        val intent = Intent(context, RestartReceiver::class.java).setAction(RestartReceiver.WAKE_UP)
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val pending = PendingIntent.getBroadcast(context, 0, intent, flags)
        if (at == null) {
            alarms(context).cancel(pending)
            return
        }
        try {
            if (mayBeExact(context)) {
                alarms(context).setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at * 1000, pending)
                return
            }
        } catch (_: SecurityException) {
            // The user has just taken the permission back.
        }
        alarms(context).setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at * 1000, pending)
    }
}
