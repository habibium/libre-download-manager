package io.github.habibium.libredownloadmanager

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import io.github.habibium.libredownloadmanager.engine.EngineException
import kotlinx.coroutines.launch

/** The buttons of the notifications. */
class NotificationActions : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = App.of(context)
        val id = intent.getLongExtra(ID, 0).toULong()
        val pending = goAsync()
        app.scope.launch {
            try {
                app.act(intent.action, id)
            } catch (_: EngineException) {
                // The download has ended or gone since the notification was shown.
            } finally {
                pending.finish()
            }
        }
    }

    private suspend fun App.act(action: String?, id: ULong) {
        val engine = downloads.engine()
        notifications.hidePaused()
        when (action) {
            PAUSE -> notifications.showPaused(engine.pause(id))
            PAUSE_ALL -> {
                engine.pauseAll()
                notifications.showPaused(null)
            }
            RESUME -> {
                notifications.hideEnded(id)
                engine.resume(id)
            }
            RESUME_ALL -> engine.resumeAll()
            CANCEL -> engine.cancel(id)
        }
    }

    companion object {
        const val ID = "id"
        const val PAUSE = "pause"
        const val PAUSE_ALL = "pause_all"
        const val RESUME = "resume"
        const val RESUME_ALL = "resume_all"
        const val CANCEL = "cancel"
    }
}
