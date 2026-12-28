package io.github.habibium.libredownloadmanager

import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.Category
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.EngineInterface
import io.github.habibium.libredownloadmanager.engine.Link
import io.github.habibium.libredownloadmanager.engine.LinkKind
import io.github.habibium.libredownloadmanager.engine.MediaRequest
import io.github.habibium.libredownloadmanager.engine.PageLinks
import kotlinx.coroutines.flow.first

/** Everything that a web page leads to, to choose from. */
@Stable
class PageForm(
    private val engine: suspend () -> EngineInterface,
    add: suspend (AddRequest) -> ULong,
    val categories: List<Category>,
    /** For pages with videos. Without it, they are pages like all others. */
    private val videos: MediaRequest? = null,
) {
    sealed interface Progress {
        data object Idle : Progress
        data object Looking : Progress
        data class Failed(val reason: String) : Progress
        data object Nothing : Progress
        data object Ready : Progress
    }

    sealed interface Filter {
        /** Everything that is no mere web page. */
        data object Files : Filter
        data class Of(val category: Category) : Filter
        data object Torrents : Filter
        data object Videos : Filter
        data object Pages : Filter
    }

    /** [id] is its place on the page. */
    class Row(val id: Int, val link: Link)

    val adder = Adder(add)
    var progress by mutableStateOf<Progress>(Progress.Idle)
        private set
    var filter by mutableStateOf<Filter>(Filter.Files)
    var search by mutableStateOf("")
    var chosen by mutableStateOf(emptySet<Int>())
        private set
    private var rows by mutableStateOf(emptyList<Row>())
    val total get() = rows.size

    /** Those that the page has, each with its number. */
    var filters by mutableStateOf(emptyList<Pair<Filter, Int>>())
        private set

    /** A name for the folder, from the title of the page. */
    var title = ""
        private set

    /** Where the links are from, even if the address has been changed since. */
    private var page = ""

    val visible by derivedStateOf {
        val wanted = search.trim()
        rows.filter { row ->
            accepts(filter, row.link) && (
                wanted.isEmpty() || listOf(row.link.title, row.link.label, row.link.url).any { it.contains(wanted, ignoreCase = true) }
            )
        }
    }

    private fun accepts(filter: Filter, link: Link) = when (filter) {
        Filter.Files -> link.kind != LinkKind.PAGE
        is Filter.Of -> link.kind == LinkKind.FILE && link.category == filter.category.id
        Filter.Torrents -> link.kind == LinkKind.TORRENT
        Filter.Videos -> link.kind == LinkKind.MEDIA
        Filter.Pages -> link.kind == LinkKind.PAGE
    }

    /** Takes as long as the site does, and ends when it is cancelled. */
    suspend fun look(address: String) {
        val link = complete(address)
        progress = Progress.Looking
        progress = try {
            show(engine().pageLinks(link, emptyList()), link)
        } catch (error: EngineException) {
            Progress.Failed(error.reason)
        } finally {
            if (progress == Progress.Looking) progress = Progress.Idle
        }
    }

    private fun show(found: PageLinks, address: String): Progress {
        page = address
        title = found.title
        rows = found.links.mapIndexed { index, link ->
            Row(index, if (link.kind == LinkKind.MEDIA && videos == null) link.copy(kind = LinkKind.PAGE) else link)
        }
        chosen = emptySet()
        search = ""
        val all = listOf(Filter.Files) + categories.map(Filter::Of) + listOf(Filter.Torrents, Filter.Videos, Filter.Pages)
        filters = all.map { filter -> filter to rows.count { accepts(filter, it.link) } }.filter { it.second > 0 }
        filter = filters.firstOrNull()?.first ?: Filter.Files
        return if (rows.isEmpty()) Progress.Nothing else Progress.Ready
    }

    fun toggle(id: Int) {
        chosen = if (id in chosen) chosen - id else chosen + id
    }

    val areAllVisibleChosen get() = visible.isNotEmpty() && visible.all { it.id in chosen }
    val isAnyVisibleChosen get() = visible.any { it.id in chosen }

    /** Leaves alone what filter and search hide. */
    fun chooseVisible(choose: Boolean) {
        val ids = visible.map { it.id }
        chosen = if (choose) chosen + ids else chosen - ids.toSet()
    }

    /** What failed stays chosen. */
    suspend fun submit(folder: String): Adder.Outcome {
        val ids = chosen.sorted()
        val items = ids.map { id ->
            val link = rows[id].link
            Adder.Item(
                link.title,
                AddRequest(
                    url = link.url,
                    referrer = page.takeIf { link.kind != LinkKind.TORRENT },
                    folder = folder.trim().ifEmpty { null },
                    media = videos.takeIf { link.kind == LinkKind.MEDIA },
                ),
            )
        }
        return adder.add(items).also { outcome ->
            val failed = outcome.failures.mapTo(HashSet()) { it.item.request.url }
            chosen = ids.filterTo(HashSet()) { rows[it].link.url in failed }
        }
    }

    companion object {
        /** Nobody types the beginning. */
        fun complete(address: String) = address.trim().let { if (it.isEmpty() || "://" in it) it else "https://$it" }
    }
}
