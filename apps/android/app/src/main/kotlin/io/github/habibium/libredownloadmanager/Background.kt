package io.github.habibium.libredownloadmanager

import android.app.Notification
import android.os.Build
import io.github.habibium.libredownloadmanager.engine.EngineException
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Keeps the process alive while downloads run. From Android 14 on this takes a job, which has no time limit
 * if the user started it, and a foreground service before. Lives on the main thread.
 */
class Background(private val app: App) {
    private enum class Phase { Idle, Requested, Running }

    private val phase = MutableStateFlow(Phase.Idle)

    /** Whether the user sees the app. */
    val visible = MutableStateFlow(false)

    /** Whether the system lets the process work. Otherwise it may stop it at any moment. */
    val allowed = combine(phase, visible) { phase, visible -> visible || phase == Phase.Running }

    fun start() {
        app.scope.launch {
            combine(app.downloads.busy, visible, app.preferences.unmeteredOnly, ::Triple)
                .collect { (busy, visible, _) -> update(busy, visible) }
        }
    }

    private var requestedUnmetered = false

    private fun update(busy: Boolean, visible: Boolean) {
        if (!busy) {
            if (app.downloads.settings.value != null) app.preferences.hasUnfinished = false
            app.notifications.hideWaiting()
            return
        }
        app.preferences.hasUnfinished = true
        val unmetered = app.preferences.unmeteredOnly.value
        val outdated = requestedUnmetered != unmetered
        when (phase.value) {
            Phase.Idle -> {}
            // Asking again ends the waiting time after an interruption.
            Phase.Requested -> if (!visible && !outdated) return
            Phase.Running -> if (!outdated || !usesJobs) return
        }
        requestedUnmetered = unmetered
        val accepted = if (usesJobs) TransferJob.schedule(app, unmetered) else TransferService.start(app)
        if (accepted && phase.value == Phase.Idle) phase.value = Phase.Requested
    }

    /** Returns once running downloads no longer depend on what the user sees. */
    suspend fun settle() {
        withTimeoutOrNull(2.seconds) {
            combine(app.downloads.busy, phase) { busy, phase -> !busy || phase != Phase.Idle }.first { it }
        }
    }

    private var runs = 0

    /** Returns when there is nothing left to do. After a cancellation the system is expected to try again. */
    suspend fun run(show: (Notification) -> Unit) {
        val run = ++runs
        phase.value = Phase.Running
        app.notifications.hideWaiting()
        var next = Phase.Idle
        try {
            app.downloads.engine()
            app.notifications.hidePaused()
            coroutineScope {
                val updates = launch { showProgress(show) }
                app.downloads.busy.first { !it }
                updates.cancel()
            }
        } catch (_: EngineException) {
            // The app shows the reason when it is opened.
        } catch (cancelled: CancellationException) {
            next = Phase.Requested
            throw cancelled
        } finally {
            if (run == runs) phase.value = next
        }
    }

    /** Without a job there is no notification of its own that could tell why nothing happens. */
    fun showWaiting() {
        val waiting = app.waiting.value ?: if (requestedUnmetered) Waiting.Unmetered else Waiting.Network
        val progress = currentProgress().copy(waiting = waiting)
        // Nobody waits for a torrent that is only sent to others.
        if (progress.downloads > 0 && !progress.seeding) app.notifications.showWaiting(progress)
    }

    fun currentNotification() = app.notifications.progress(currentProgress())

    private fun currentProgress() = Progress.of(
        app.downloads.items.value.map { it.info }.filter { it.canPause },
        app.waiting.value,
    )

    private suspend fun showProgress(show: (Notification) -> Unit) {
        var shown: Progress? = null
        while (true) {
            val progress = currentProgress()
            if (progress != shown && progress.downloads > 0) {
                show(app.notifications.progress(progress))
                shown = progress
            }
            delay(1.seconds)
        }
    }

    private companion object {
        val usesJobs = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE
    }
}
