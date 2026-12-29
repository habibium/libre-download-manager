package io.github.habibium.libredownloadmanager

import android.app.Activity
import android.app.Application
import android.content.Context
import android.os.Bundle
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn

class App : Application() {
    val scope = MainScope()
    lateinit var preferences: Preferences
        private set
    lateinit var notifications: Notifications
        private set
    lateinit var background: Background
        private set
    lateinit var downloads: Downloads
        private set

    /** Why queued downloads do not start, apart from the limit of simultaneous ones. */
    lateinit var waiting: StateFlow<Waiting?>
        private set

    override fun attachBaseContext(base: Context) = super.attachBaseContext(Language.wrap(base))

    override fun onCreate() {
        super.onCreate()
        preferences = Preferences(this)
        notifications = Notifications(this)
        background = Background(this)
        val network = NetworkMonitor(this)
        waiting = combine(network.connection, preferences.unmeteredOnly, ::waitingFor)
            .stateIn(scope, SharingStarted.Eagerly, waitingFor(network.connection.value, preferences.unmeteredOnly.value))
        downloads = Downloads(
            context = this,
            scope = scope,
            proxy = network.proxy,
            mayRun = combine(waiting, background.allowed) { waiting, allowed -> waiting == null && allowed },
            onEnded = { notifications.showEnded(it, silent = background.visible.value) },
            onEndObsolete = notifications::hideEnded,
        )
        background.start()
        registerActivityLifecycleCallbacks(VisibilityTracker { background.visible.value = it })
    }

    companion object {
        fun of(context: Context) = context.applicationContext as App
    }
}

fun waitingFor(connection: Connection, unmeteredOnly: Boolean): Waiting? = when {
    connection == Connection.None -> Waiting.Network
    connection == Connection.Metered && unmeteredOnly -> Waiting.Unmetered
    else -> null
}

private class VisibilityTracker(private val onChange: (Boolean) -> Unit) : Application.ActivityLifecycleCallbacks {
    private var started = 0

    override fun onActivityStarted(activity: Activity) = onChange(++started > 0)
    override fun onActivityStopped(activity: Activity) = onChange(--started > 0)
    override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) = Unit
    override fun onActivityResumed(activity: Activity) = Unit
    override fun onActivityPaused(activity: Activity) = Unit
    override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit
    override fun onActivityDestroyed(activity: Activity) = Unit
}
