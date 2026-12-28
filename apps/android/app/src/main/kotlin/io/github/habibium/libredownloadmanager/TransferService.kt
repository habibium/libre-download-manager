package io.github.habibium.libredownloadmanager

import android.annotation.SuppressLint
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.os.PowerManager
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch

/** Downloads in the background before Android 14, and after an alarm. */
class TransferService : Service() {
    private var work: Job? = null
    private lateinit var wakeLock: PowerManager.WakeLock

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        isRunning = true
        wakeLock = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "$packageName:downloads")
        wakeLock.setReferenceCounted(false)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val app = App.of(this)
        startForeground(
            Notifications.PROGRESS_ID,
            app.background.currentNotification(),
            ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
        )
        if (work?.isActive == true) return START_STICKY
        @SuppressLint("WakelockTimeout") // Large files take hours. It is released when the work ends.
        wakeLock.acquire()
        work = app.scope.launch {
            val manager = getSystemService(NotificationManager::class.java)
            app.background.run { manager.notify(Notifications.PROGRESS_ID, it) }
            wakeLock.release()
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
        }
        return START_STICKY
    }

    /** From Android 15 on, after six hours. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        val app = App.of(this)
        val work = work
        app.scope.launch {
            work?.cancelAndJoin()
            app.background.goOnAsJob()
        }
        stopSelf()
    }

    override fun onDestroy() {
        isRunning = false
        work?.cancel()
        wakeLock.release()
        super.onDestroy()
    }

    companion object {
        var isRunning = false
            private set

        fun start(context: Context): Boolean = try {
            context.startForegroundService(Intent(context, TransferService::class.java))
            true
        } catch (_: IllegalStateException) {
            // Not allowed from the background; the downloads go on once the app is open again.
            false
        }
    }
}
