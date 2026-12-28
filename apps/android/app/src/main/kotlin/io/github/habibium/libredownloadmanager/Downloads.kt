package io.github.habibium.libredownloadmanager

import android.content.Context
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.Config
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadDetails
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.Engine
import io.github.habibium.libredownloadmanager.engine.EngineEvent
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.EngineInterface
import io.github.habibium.libredownloadmanager.engine.EngineListener
import io.github.habibium.libredownloadmanager.engine.Settings
import io.github.habibium.libredownloadmanager.engine.Stats
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** The one engine of this process and what it has reported. */
class Downloads(
    private val context: Context,
    private val scope: CoroutineScope,
    proxy: Flow<SystemProxy?>,
    /** Whether the engine may use the network now. */
    mayRun: Flow<Boolean>,
    onEnded: (Download) -> Unit,
    onEndObsolete: (ULong) -> Unit,
) {
    private val list = DownloadList(onEnded, onEndObsolete)
    private val opening = Mutex()
    private val openEngine = MutableStateFlow<EngineInterface?>(null)
    private val mutableSettings = MutableStateFlow<Settings?>(null)
    private val mutableProblem = MutableStateFlow<String?>(null)
    private val messageQueue = Channel<String>(Channel.BUFFERED)

    val items get() = list.items
    val busy get() = list.busy
    val status get() = list.status
    val nextStart get() = list.nextStart

    /** Unknown until the engine is open. */
    val settings: StateFlow<Settings?> = mutableSettings

    /** Why the engine could not be opened. */
    val problem: StateFlow<String?> = mutableProblem

    /** What went wrong with something the user asked for. */
    val messages = messageQueue.receiveAsFlow()

    fun lookAtClock() = list.lookAtClock()

    init {
        scope.launch {
            combine(openEngine.filterNotNull(), proxy, ::Pair).collect { (engine, proxy) ->
                engine.setSystemProxy(proxy?.address, proxy?.bypass.orEmpty())
            }
        }
        scope.launch {
            combine(openEngine.filterNotNull(), mayRun.distinctUntilChanged(), ::Pair).collectLatest { (engine, mayRun) ->
                if (mayRun) {
                    engine.release()
                } else {
                    // One screen may be about to replace another, or one network another.
                    delay(1.seconds)
                    engine.hold()
                }
            }
        }
    }

    /** With the saved downloads already in [items]. */
    suspend fun engine(): EngineInterface = openEngine.value ?: opening.withLock {
        openEngine.value ?: openNew().also {
            settings.filterNotNull().first()
            openEngine.value = it
        }
    }

    /** Whether this app has brought the programs for videos along. */
    var fetchesVideos by mutableStateOf(false)

    /** Replaced where screens are tried out without a real engine. */
    var opener: (EngineListener) -> EngineInterface = { listener ->
        NativeLibrary.init(context)
        val programs = Programs.find(context)
        fetchesVideos = programs != null
        val config = Config(
            stateDir = File(context.noBackupFilesDir, "engine").path,
            defaultDownloadDir = Folders.downloads.path,
            held = true,
            media = programs,
        )
        Engine.open(config, listener)
    }

    private suspend fun openNew(): EngineInterface = withContext(Dispatchers.IO) {
        try {
            opener(object : EngineListener {
                override fun onEvent(event: EngineEvent) = receive(event)
            }).also { mutableProblem.value = null }
        } catch (error: EngineException) {
            mutableProblem.value = error.reason
            throw error
        }
    }

    private fun receive(event: EngineEvent) {
        list.receive(event)
        when (event) {
            is EngineEvent.Snapshot -> mutableSettings.value = event.settings
            is EngineEvent.SettingsChanged -> mutableSettings.value = event.settings
            else -> {}
        }
    }

    /** Opens the engine unless it is open already. A failure shows up as [problem]. */
    fun open() = launch { }

    /** Goes on even if the screen that asked for it is gone. */
    fun launch(action: suspend EngineInterface.() -> Unit) {
        scope.launch {
            try {
                engine().action()
            } catch (error: EngineException) {
                if (openEngine.value != null) messageQueue.trySend(error.reason)
            }
        }
    }

    /** For a view that is visible at the moment. Null once the download is gone. */
    suspend fun details(id: ULong): DownloadDetails? = withContext(Dispatchers.Default) {
        try {
            engine().details(id)
        } catch (_: EngineException) {
            null
        }
    }

    suspend fun stats(): Stats? = withContext(Dispatchers.Default) {
        try {
            engine().stats()
        } catch (_: EngineException) {
            null
        }
    }

    /** Entries that the user has removed but can still bring back. */
    class Removal internal constructor(
        val ids: Set<ULong>,
        /** As they were before. */
        internal val pausing: Deferred<List<Download>>,
    )

    private var removal: Removal? = null

    /** Takes entries off the list and pauses them, but removes them only with [finishRemoval]. Main thread. */
    fun removeSoon(downloads: List<Download>): Removal {
        finishRemoval()
        val ids = downloads.mapTo(HashSet()) { it.id }
        list.hide(ids)
        // To pause a torrent that is complete would end its seeding.
        val running = downloads.filter { it.canPause && it.state != DownloadState.SEEDING }
        val pausing = scope.async { running.filter { succeeds { pause(it.id) } } }
        return Removal(ids, pausing).also { removal = it }
    }

    /** For which the user is looking for a new link in the browser. */
    val awaited = MutableStateFlow<ULong?>(null)

    suspend fun renew(id: ULong, link: String) {
        engine().renew(id, AddRequest(url = link))
        awaited.compareAndSet(id, null)
    }

    private suspend fun succeeds(action: suspend EngineInterface.() -> Unit) = try {
        engine().action()
        true
    } catch (_: EngineException) {
        false
    }

    fun undo(removal: Removal) {
        if (this.removal !== removal) return
        this.removal = null
        list.show(removal.ids)
        scope.launch {
            for (before in removal.pausing.await()) {
                succeeds { if (before.state == DownloadState.QUEUED) putBack(before) else resume(before.id) }
            }
        }
    }

    /**
     * With the time it had. "Resume" would start it right now, also outside of the hours for downloads, and the engine takes
     * what is paused back into the queue only with a time that is still to come.
     */
    private suspend fun EngineInterface.putBack(before: Download) {
        setStartAt(before.id, (System.currentTimeMillis() / 1000 + 60).toULong())
        setStartAt(before.id, before.startAt)
    }

    /** Does nothing if [removal] is not the last one any more. */
    fun finishRemoval(removal: Removal? = this.removal) {
        if (removal == null || this.removal !== removal) return
        this.removal = null
        val ids = removal.ids
        scope.launch {
            removal.pausing.await()
            for (id in ids) {
                try {
                    engine().remove(id, deleteFile = false)
                } catch (error: EngineException) {
                    list.show(setOf(id))
                    if (error !is EngineException.NotFound) messageQueue.trySend(error.reason)
                }
            }
        }
    }

    /** Returns once the download is in [items]. Main thread. */
    suspend fun add(request: AddRequest): ULong {
        val id = engine().add(request).id
        // A torrent that was just removed is not added again, but comes back.
        removal?.takeIf { id in it.ids }?.let(::undo)
        items.first { items -> items.any { it.id == id } }
        return id
    }
}

/** Fit for the user. */
val EngineException.reason: String
    get() = when (this) {
        is EngineException.NotFound -> reason
        is EngineException.Invalid -> reason
        is EngineException.Rejected -> reason
        is EngineException.WrongState -> reason
        is EngineException.Known -> reason
        is EngineException.NoMedia -> reason
        is EngineException.NeedsLogin -> reason
        is EngineException.NoTools -> reason
        is EngineException.Io -> reason
    }.replaceFirstChar(Char::titlecase)
