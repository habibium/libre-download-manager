package io.github.habibium.libredownloadmanager.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay

/**
 * What [load] says, again every [interval] while the screen is visible and [active], and once more after that.
 * Keeps the last answer if there is none. [key] tells what it is about.
 */
@Composable
fun <T : Any> rememberPolled(key: Any?, active: Boolean, interval: Duration = 1.seconds, load: suspend () -> T?): State<T?> {
    val owner = LocalLifecycleOwner.current
    val state = remember(key) { mutableStateOf<T?>(null) }
    LaunchedEffect(key, active, owner) {
        owner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            do {
                load()?.let { state.value = it }
                delay(interval)
            } while (active)
        }
    }
    return state
}
