package io.github.habibium.libredownloadmanager

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.os.Build
import android.text.format.Formatter
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import kotlin.math.roundToInt

/** Why queued downloads do not start. */
enum class Waiting(@param:StringRes val text: Int) {
    Network(R.string.waiting_for_network),
    Unmetered(R.string.waiting_for_wifi),
}

/** What the running downloads look like together. Equal contents need no new notification. */
data class Progress(
    val downloads: Int,
    /** The only one, if there is just one. */
    val single: ULong?,
    val title: String?,
    val text: String,
    val lines: List<String>,
    /** From 0 to 100, or null if unknown. */
    val percent: Int?,
    val speed: ULong,
    val queued: Int,
    val waiting: Waiting?,
) {
    companion object {
        private const val MAX_LINES = 5

        fun of(unfinished: List<Download>, waiting: Waiting?): Progress {
            val (queued, running) = unfinished.partition { it.state == DownloadState.QUEUED }
            val single = unfinished.singleOrNull()
            val measured = unfinished.filter { it.total != null }
            val total = measured.sumOf { it.total ?: 0uL }
            val downloaded = measured.sumOf { it.downloaded }
            return Progress(
                downloads = unfinished.size,
                single = single?.id,
                title = single?.filename,
                text = single?.summary.orEmpty(),
                lines = if (single != null) emptyList() else running.sortedByDescending { it.id }.take(MAX_LINES).map(::line),
                percent = if (total > 0uL) percent(downloaded, total) else null,
                speed = running.sumOf { it.speed },
                queued = queued.size,
                waiting = waiting.takeIf { running.isEmpty() },
            )
        }

        private fun line(download: Download): String {
            val percent = download.total?.takeIf { it > 0uL }?.let { percent(download.downloaded, it) }
            return if (percent == null) download.filename else "$percent % · ${download.filename}"
        }

        private fun percent(part: ULong, whole: ULong) =
            (part.toDouble() / whole.toDouble() * 100).roundToInt().coerceIn(0, 100)
    }
}

class Notifications(private val context: Context) {
    private val manager = context.getSystemService(NotificationManager::class.java)

    init {
        val progress = NotificationChannel(
            PROGRESS,
            context.getString(R.string.channel_progress),
            NotificationManager.IMPORTANCE_LOW,
        )
        progress.setShowBadge(false)
        val ended = NotificationChannel(
            ENDED,
            context.getString(R.string.channel_ended),
            NotificationManager.IMPORTANCE_DEFAULT,
        )
        manager.createNotificationChannels(listOf(progress, ended))
    }

    fun progress(progress: Progress): Notification {
        val waiting = progress.waiting?.let { context.getString(it.text) }
        val single = progress.single
        val builder = builder(PROGRESS)
            .setContentIntent(openApp())
            .setCategory(Notification.CATEGORY_PROGRESS)
            .setOngoing(true)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            builder.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
        }
        if (single != null) {
            builder.setContentTitle(progress.title)
                .setContentText(waiting ?: progress.text)
                .addAction(action(R.drawable.ic_pause, R.string.pause, NotificationActions.PAUSE, single))
                .addAction(action(R.drawable.ic_close, R.string.cancel_download, NotificationActions.CANCEL, single))
        } else if (progress.downloads == 0) {
            // The engine is still opening.
            builder.setContentTitle(context.getString(R.string.starting))
        } else {
            val speed = context.getString(R.string.speed, Formatter.formatShortFileSize(context, progress.speed.toLong()))
            val more = context.resources.getQuantityString(R.plurals.queued, progress.queued, progress.queued)
            val text = waiting ?: listOfNotNull(speed, more.takeIf { progress.queued > 0 }).joinToString(" · ")
            builder.setContentTitle(
                context.resources.getQuantityString(R.plurals.downloads, progress.downloads, progress.downloads),
            )
                .setContentText(text)
                .addAction(action(R.drawable.ic_pause, R.string.pause_all, NotificationActions.PAUSE_ALL))
            if (progress.lines.isNotEmpty()) {
                val style = Notification.InboxStyle().setSummaryText(text)
                progress.lines.forEach(style::addLine)
                builder.setStyle(style)
            }
        }
        if (progress.waiting == null) builder.setProgress(100, progress.percent ?: 0, progress.percent == null)
        return builder.build()
    }

    /** Stays after pausing from the notification, so that resuming is possible from there as well. */
    fun showPaused(download: Download?) {
        val builder = builder(PROGRESS).setContentIntent(openApp()).setAutoCancel(true)
        if (download != null) {
            builder.setContentTitle(download.filename)
                .setContentText(download.summary)
                .addAction(action(R.drawable.ic_play_arrow, R.string.resume, NotificationActions.RESUME, download.id))
                .addAction(
                    action(R.drawable.ic_close, R.string.cancel_download, NotificationActions.CANCEL, download.id),
                )
        } else {
            builder.setContentTitle(context.getString(R.string.downloads_paused))
                .addAction(action(R.drawable.ic_play_arrow, R.string.resume_all, NotificationActions.RESUME_ALL))
        }
        manager.notify(PAUSED_ID, builder.build())
    }

    fun hidePaused() = manager.cancel(PAUSED_ID)

    fun showWaiting(progress: Progress) = manager.notify(WAITING_ID, progress(progress))

    fun hideWaiting() = manager.cancel(WAITING_ID)

    fun showEnded(download: Download, silent: Boolean) {
        val builder = builder(ENDED)
            .setAutoCancel(true)
            .setShowWhen(true)
        when (download.state) {
            DownloadState.COMPLETED ->
                builder.setContentTitle(context.getString(R.string.download_finished))
                    .setContentText(download.filename)
                    .setContentIntent(openFile(download))
            DownloadState.FAILED -> {
                val text = "${download.filename}: ${download.error.orEmpty()}"
                builder.setContentTitle(context.getString(R.string.download_failed))
                    .setContentText(text)
                    .setStyle(Notification.BigTextStyle().bigText(text))
                    .setContentIntent(openApp())
                    .addAction(action(R.drawable.ic_refresh, R.string.retry, NotificationActions.RESUME, download.id))
            }
            else -> return
        }
        if (silent) builder.setGroup("silent").setGroupAlertBehavior(Notification.GROUP_ALERT_SUMMARY)
        manager.notify(ENDED_TAG, download.id.toInt(), builder.build())
    }

    fun hideEnded(id: ULong) = manager.cancel(ENDED_TAG, id.toInt())

    private fun builder(channel: String) = Notification.Builder(context, channel)
        .setSmallIcon(R.drawable.ic_notification)
        .setColor(context.getColor(R.color.brand))
        .setOnlyAlertOnce(true)
        .setShowWhen(false)

    private fun openApp(): PendingIntent {
        val intent = Intent(context, MainActivity::class.java).setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
    }

    private fun openFile(download: Download): PendingIntent {
        val intent = Intent(context, OpenFileActivity::class.java).putExtra(OpenFileActivity.PATH, download.path)
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        return PendingIntent.getActivity(context, download.id.toInt(), intent, flags)
    }

    private fun action(@DrawableRes icon: Int, @StringRes label: Int, action: String, id: ULong = 0uL): Notification.Action {
        val intent = Intent(context, NotificationActions::class.java)
            .setAction(action)
            .putExtra(NotificationActions.ID, id.toLong())
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        return Notification.Action.Builder(
            Icon.createWithResource(context, icon),
            context.getString(label),
            PendingIntent.getBroadcast(context, id.toInt(), intent, flags),
        ).build()
    }

    companion object {
        const val PROGRESS_ID = 1
        private const val PAUSED_ID = 2
        private const val WAITING_ID = 3
        private const val ENDED_TAG = "ended"
        private const val PROGRESS = "progress"
        private const val ENDED = "ended"
    }
}
