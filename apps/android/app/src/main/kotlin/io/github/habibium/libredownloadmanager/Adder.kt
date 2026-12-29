package io.github.habibium.libredownloadmanager

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.ui.Question
import kotlinx.coroutines.CompletableDeferred

/** Adds downloads one after the other, and asks about those that are in the list already. */
@Stable
class Adder(private val add: suspend (AddRequest) -> ULong) {
    /** [name] is for messages. */
    class Item(val name: String, val request: AddRequest)

    class Failure(val item: Item, val reason: String)

    class Outcome(val total: Int, val added: List<ULong>, val failures: List<Failure>, /** Left as it is. */ val known: ULong?)

    /** [first] is one of the [count] that are in the list already, out of [total]. */
    class Question(val first: String, val count: Int, val total: Int, private val answer: CompletableDeferred<Boolean>) {
        fun answer(again: Boolean) = answer.complete(again)
    }

    /** Set until somebody answers. */
    var question by mutableStateOf<Question?>(null)
        private set

    /** The number of the one that is being added, if there are several, and how many there are. */
    var progress by mutableStateOf<Pair<Int, Int>?>(null)
        private set

    suspend fun add(items: List<Item>): Outcome {
        val added = mutableListOf<ULong>()
        val failures = mutableListOf<Failure>()
        val known = mutableListOf<Item>()
        var newest: ULong? = null

        suspend fun add(item: Item, again: Boolean) {
            try {
                added += add(item.request.copy(refuseKnown = !again))
            } catch (error: EngineException.Known) {
                known += item
                newest = error.id
            } catch (error: EngineException) {
                failures += Failure(item, error.reason)
            }
        }

        try {
            items.forEachIndexed { index, item ->
                if (items.size > 1) progress = index + 1 to items.size
                add(item, again = false)
            }
        } finally {
            progress = null
        }
        if (known.isNotEmpty() && ask(known, items.size)) {
            newest = null
            for (item in known.toList()) add(item, again = true)
        }
        return Outcome(items.size, added, failures, newest)
    }

    private suspend fun ask(known: List<Item>, total: Int): Boolean {
        val answer = CompletableDeferred<Boolean>()
        question = Question(known.first().name, known.size, total, answer)
        return try {
            answer.await()
        } finally {
            question = null
        }
    }
}
